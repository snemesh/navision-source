// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Resources now: memory and swap, how long tasks waited for the
//! processor, memory and disks (pressure stall information), the load, the
//! busiest programs over one second, the processor's heat and whether it
//! slowed for it, and how its clock is governed.

use super::Ctx;
use crate::facts::Pressure;
use crate::model::Section;
use nova_words::memory;
use std::time::Duration;

/// Between the two readings of the processes, for their share of the
/// processor: one second is what «Мониторинг» shows a rate over, and the
/// report waits it once.
const SAMPLE: Duration = Duration::from_secs(1);
/// The busiest programs named.
const BUSIEST: usize = 6;

/// `some avg10=… avg60=…` / `full …` of a `/proc/pressure` file.
pub fn parse_pressure(text: &str) -> Pressure {
    let avg60 = |kind: &str| {
        text.lines().find(|l| l.starts_with(kind)).and_then(|l| l.split_whitespace().find_map(|w| w.strip_prefix("avg60=")?.parse::<f32>().ok())).unwrap_or(0.0)
    };
    Pressure { some60: avg60("some"), full60: avg60("full") }
}

fn pct(x: f32) -> String {
    format!("{} %", nova_words::decimal(x as f64, 1))
}

pub fn read(cx: &mut Ctx<'_>) -> Section {
    let mut s = Section::new("Ресурсы");
    let root = cx.host.root().clone();
    match nova_monitor::mem::read(&root) {
        Some(m) => {
            s.row("Память", format!("занято {} из {}, доступно {}", memory(m.used), memory(m.total), memory(m.available)));
            s.row("Подкачка", if m.swap_total == 0 { "нет".into() } else { format!("занято {} из {}", memory(m.swap_used), memory(m.swap_total)) });
            (cx.facts.mem_total, cx.facts.mem_available, cx.facts.swap_total, cx.facts.swap_used) = (m.total, m.available, m.swap_total, m.swap_used);
        }
        None => cx.gap("память", "нет /proc/meminfo"),
    }
    let zram: Vec<String> = root.names("sys/block").into_iter().filter(|n| n.starts_with("zram")).collect();
    if !zram.is_empty() {
        s.row("zram", zram.join(", "));
    }
    let mut pressures = Vec::new();
    for (name, word) in [("cpu", "процессор"), ("memory", "память"), ("io", "диски")] {
        match root.text(&format!("proc/pressure/{name}")) {
            Some(t) => {
                let p = parse_pressure(&t);
                pressures.push(format!("{word}: ждали {} времени, все — {}", pct(p.some60), pct(p.full60)));
                match name {
                    "cpu" => cx.facts.cpu_pressure = Some(p),
                    "memory" => cx.facts.mem_pressure = Some(p),
                    _ => cx.facts.io_pressure = Some(p),
                }
            }
            None => {
                cx.gap("давление ресурсов (PSI)", "ядро без /proc/pressure (выключено psi=0 или старое ядро)");
                break;
            }
        }
    }
    s.block("Ожидание ресурсов за последнюю минуту (PSI)", pressures, 3);
    if let Some(load) = nova_monitor::cpu::load(&root) {
        s.row("Нагрузка (1, 5, 15 мин)", format!("{:.2} {:.2} {:.2} на {}", load[0], load[1], load[2], nova_words::count(cx.facts.threads, ["поток",
            "потока", "потоков"])));
        cx.facts.load1 = Some(load[0]);
    }
    busiest(cx, &mut s);
    heat(cx, &mut s);
    let governor = cx.line("sys/devices/system/cpu/cpu0/cpufreq/scaling_governor");
    let epp = cx.line("sys/devices/system/cpu/cpu0/cpufreq/energy_performance_preference");
    s.row("Управление частотой", [governor, epp].into_iter().flatten().collect::<Vec<_>>().join(", "));
    if let crate::host::Ran::Out(p) = cx.host.run("powerprofilesctl", &["get"]) {
        s.row("Профиль питания", p.trim());
    }
    s
}

/// The programs that took the most of the processor over [`SAMPLE`].
fn busiest(cx: &mut Ctx<'_>, s: &mut Section) {
    let mut sampler = nova_monitor::Sampler::new(cx.host.root().clone());
    sampler.sample();
    std::thread::sleep(SAMPLE);
    let snap = sampler.sample();
    let mut groups = snap.procs.groups;
    groups.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    let lines: Vec<String> = groups.iter().take(BUSIEST).map(|g| cx.red.line(&format!("{} — процессор {}, память {}", g.name, pct(g.cpu * 100.0),
        memory(g.rss)))).collect();
    cx.facts.busiest = groups.iter().take(BUSIEST).map(|g| (cx.red.line(&g.name), g.cpu)).collect();
    s.row("Процессор занят", pct(snap.cpu * 100.0));
    s.block(format!("Самые занятые программы (за {} с)", SAMPLE.as_secs()), lines, BUSIEST);
    groups.sort_by_key(|g| std::cmp::Reverse(g.rss));
    let memory: Vec<String> = groups.iter().take(BUSIEST).map(|g| cx.red.line(&format!("{} — {}", g.name, memory(g.rss)))).collect();
    s.block("Больше всего памяти", memory, BUSIEST);
}

fn heat(cx: &mut Ctx<'_>, s: &mut Section) {
    let root = cx.host.root().clone();
    let sensors = nova_monitor::hwmon::read(&root);
    match sensors.cpu() {
        Some(t) => {
            s.row("Температура процессора", format!("{} °C", nova_words::decimal(t.celsius as f64, 0)));
            cx.facts.cpu_celsius = Some(t.celsius);
        }
        None => cx.gap("температура процессора", "датчик не найден (виртуальная машина или нет модуля hwmon)"),
    }
    if let Some(g) = sensors.gpu() {
        s.row("Температура графики", format!("{} °C", nova_words::decimal(g.celsius as f64, 0)));
    }
    let cores = root.names("sys/devices/system/cpu").into_iter().filter(|n| n.strip_prefix("cpu").is_some_and(|r| r.bytes().all(|b| b.is_ascii_digit())));
    let throttled: Vec<u64> = cores.filter_map(|c| root.number::<u64>(&format!("sys/devices/system/cpu/{c}/thermal_throttle/core_throttle_count"))).collect();
    if !throttled.is_empty() {
        let sum: u64 = throttled.iter().sum();
        s.row("Замедления от перегрева с загрузки", sum.to_string());
        cx.facts.throttled = Some(sum);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_reads_the_minute() {
        let p = parse_pressure("some avg10=20.28 avg60=33.00 avg300=23.26 total=1\nfull avg10=0.00 avg60=1.50 avg300=0.00 total=0\n");
        assert_eq!(p, Pressure { some60: 33.0, full60: 1.5 });
        assert_eq!(parse_pressure("some avg10=1.00 avg60=2.00 avg300=0 total=1\n").full60, 0.0, "cpu has no full line on old kernels");
    }
}
