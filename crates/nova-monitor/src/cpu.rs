// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The processor: how busy each thread is (`/proc/stat` between two
//! samples), the run queue (`/proc/loadavg`), the clock and the model.

use crate::fs::Root;

/// Jiffies a CPU spent, busy and in all, since boot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ticks {
    pub busy: u64,
    pub total: u64,
}

impl Ticks {
    /// The busy share between `before` and `self`, 0..=1.
    pub fn share_since(self, before: Ticks) -> f32 {
        let total = self.total.saturating_sub(before.total);
        if total == 0 {
            return 0.0;
        }
        (self.busy.saturating_sub(before.busy) as f64 / total as f64).clamp(0.0, 1.0) as f32
    }
}

/// `/proc/stat`'s `cpu` lines: the whole processor first, then each thread
/// by its number (`cpuN`): a thread taken offline drops out of the list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stat {
    pub all: Ticks,
    pub threads: Vec<(u32, Ticks)>,
}

impl Stat {
    /// Each thread's busy share since `before`, matched by its number, not
    /// by position: one gone offline does not shift the ones after it, and
    /// one just come online (nothing to compare with) reads 0.
    pub fn shares_since(&self, before: &Stat) -> Vec<f32> {
        let then = |id: u32| before.threads.iter().find(|(b, _)| *b == id).map(|(_, t)| *t);
        self.threads.iter().map(|&(id, now)| then(id).map_or(0.0, |b| now.share_since(b))).collect()
    }
}

/// One `cpu…` line: user nice system idle iowait irq softirq steal (guest
/// time is already in user and nice). Idle and iowait are not busy.
fn ticks(fields: &[u64]) -> Ticks {
    let total: u64 = fields.iter().take(8).sum();
    let idle = fields.get(3).copied().unwrap_or(0) + fields.get(4).copied().unwrap_or(0);
    Ticks { busy: total.saturating_sub(idle), total }
}

pub fn parse_stat(text: &str) -> Stat {
    let mut stat = Stat::default();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let Some(name) = words.next() else { continue };
        if !name.starts_with("cpu") {
            continue;
        }
        let fields: Vec<u64> = words.filter_map(|w| w.parse().ok()).collect();
        if name == "cpu" {
            stat.all = ticks(&fields);
        } else if let Ok(id) = name["cpu".len()..].parse() {
            stat.threads.push((id, ticks(&fields)));
        }
    }
    stat
}

pub fn read_stat(root: &Root) -> Option<Stat> {
    Some(parse_stat(&root.text("proc/stat")?))
}

/// `/proc/loadavg`: how many want the processor, over 1, 5 and 15 minutes.
pub fn load(root: &Root) -> Option<[f32; 3]> {
    let text = root.text("proc/loadavg")?;
    let mut w = text.split_whitespace().map(|x| x.parse::<f32>().ok());
    Some([w.next()??, w.next()??, w.next()??])
}

/// The processor's name as the kernel gives it («AMD Ryzen 9 9900X
/// 12-Core Processor»), without the noise at its end.
pub fn model(root: &Root) -> Option<String> {
    let text = root.text("proc/cpuinfo")?;
    let name = text.lines().find_map(|l| l.strip_prefix("model name")?.split_once(':').map(|(_, v)| v.trim().to_string()))?;
    let name = name.split(" with ").next().unwrap_or(&name);
    let name = name.trim_end_matches(" Processor");
    // «12-Core» repeats what the thread count says.
    let name = match name.rsplit_once(' ') {
        Some((head, tail)) if tail.ends_with("-Core") => head,
        _ => name,
    };
    Some(name.trim().to_string())
}

/// The mean clock of the threads now, GHz, and the highest one any can
/// reach (`cpufreq`); `None` without cpufreq.
pub fn clock(root: &Root) -> Option<(f32, f32)> {
    let mut sum = 0u64;
    let mut n = 0u64;
    let mut max = 0u64;
    for name in root.names("sys/devices/system/cpu") {
        if !name.strip_prefix("cpu").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())) {
            continue;
        }
        if let Some(khz) = root.number::<u64>(&format!("sys/devices/system/cpu/{name}/cpufreq/scaling_cur_freq")) {
            sum += khz;
            n += 1;
        }
        if let Some(khz) = root.number::<u64>(&format!("sys/devices/system/cpu/{name}/cpufreq/cpuinfo_max_freq")) {
            max = max.max(khz);
        }
    }
    (n > 0).then(|| (sum as f32 / n as f32 / 1e6, max as f32 / 1e6))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::fake::Fake;

    #[test]
    fn busy_share_is_what_is_not_idle_between_two_samples() {
        let a = parse_stat("cpu  100 0 100 800 0 0 0 0 0 0\ncpu0 50 0 50 400 0 0 0 0\ncpu1 50 0 50 400 0 0 0 0\nintr 1 2\n");
        let b = parse_stat("cpu  200 0 200 900 100 0 0 0 0 0\ncpu0 150 0 100 450 0 0 0 0\ncpu1 50 0 100 450 100 0 0 0\n");
        assert_eq!(a.threads.len(), 2);
        // 200 busy of 400 in all; iowait counts as idle.
        assert!((b.all.share_since(a.all) - 0.5).abs() < 1e-6);
        let shares = b.shares_since(&a);
        assert!((shares[0] - 0.75).abs() < 1e-6);
        assert!((shares[1] - 0.25).abs() < 1e-6);
        assert_eq!(a.all.share_since(a.all), 0.0, "no time passed: idle, not NaN");
    }

    /// A thread taken offline (`echo 0 > cpu1/online`) leaves `/proc/stat`
    /// without its line: the threads after it keep their own past.
    #[test]
    fn a_thread_going_offline_does_not_shift_the_others() {
        let a = parse_stat("cpu  5000 0 0 7000 0 0 0 0\ncpu0 0 0 0 1000 0 0 0 0\ncpu1 5000 0 0 5000 0 0 0 0\ncpu2 0 0 0 1000 0 0 0 0\n");
        let b = parse_stat("cpu  5100 0 0 7100 0 0 0 0\ncpu0 0 0 0 1100 0 0 0 0\ncpu2 100 0 0 1000 0 0 0 0\n");
        assert_eq!(b.shares_since(&a), vec![0.0, 1.0], "cpu0 idle, cpu2 busy all the time");
        // cpu1 back online: nothing to compare it with yet.
        let c = parse_stat("cpu  5200 0 0 7200 0 0 0 0\ncpu0 0 0 0 1200 0 0 0 0\ncpu1 5000 0 0 5000 0 0 0 0\ncpu2 100 0 0 1100 0 0 0 0\n");
        assert_eq!(c.shares_since(&b), vec![0.0, 0.0, 0.0]);
    }

    #[test]
    fn model_loses_the_core_count_and_the_word_processor() {
        let f = Fake::new("cpu");
        f.file("proc/cpuinfo", "processor\t: 0\nmodel name\t: AMD Ryzen 9 9900X 12-Core Processor\n");
        assert_eq!(model(&f.root()).as_deref(), Some("AMD Ryzen 9 9900X"));
        f.file("proc/cpuinfo", "model name\t: Intel(R) Core(TM) i7-1165G7 @ 2.80GHz\n");
        assert_eq!(model(&f.root()).as_deref(), Some("Intel(R) Core(TM) i7-1165G7 @ 2.80GHz"));
    }

    #[test]
    fn load_and_clock() {
        let f = Fake::new("cpu-clock");
        f.file("proc/loadavg", "1.65 6.78 7.38 2/1700 52011\n")
            .file("sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq", "4000000\n")
            .file("sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq", "5662000\n")
            .file("sys/devices/system/cpu/cpu1/cpufreq/scaling_cur_freq", "1000000\n")
            .file("sys/devices/system/cpu/cpufreq/policy0/x", "");
        let root = f.root();
        assert_eq!(load(&root), Some([1.65, 6.78, 7.38]));
        let (now, max) = clock(&root).expect("cpufreq");
        assert!((now - 2.5).abs() < 1e-4 && (max - 5.662).abs() < 1e-4);
    }
}
