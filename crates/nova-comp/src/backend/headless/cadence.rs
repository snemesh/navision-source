// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--voice-bench N`: the cadence of N frames of a talking orb, as they
//! were shown, not a tight loop of draws: intervals, repeated images, the
//! age of the orb's image, build and GPU times.

use std::time::{Duration, Instant};

/// Measures completed continuous frames rather than a tight-loop draw benchmark.
#[derive(Default)]
pub(super) struct Cadence {
    previous: Option<Instant>,
    source_time: Option<f32>,
    pub intervals: Vec<f64>,
    duplicates: usize,
    ages: Vec<f64>,
    pub build: Vec<f64>,
    pub draw: Vec<f64>,
}
impl Cadence {
    pub fn record(&mut self, now: Instant, source_time: Option<f32>, age:Option<Duration>) {
        if let Some(previous) = self.previous {
            self.intervals.push(now.duration_since(previous).as_secs_f64()*1000.);
            if source_time == self.source_time { self.duplicates += 1; }
        }
        if let Some(age)=age {self.ages.push(age.as_secs_f64()*1000.);}
        self.previous=Some(now); self.source_time=source_time;
    }
    pub fn report(&mut self) {
        let total: f64 = self.intervals.iter().sum();
        self.intervals.sort_by(f64::total_cmp);
        let n=self.intervals.len();
        self.ages.sort_by(f64::total_cmp);
        let age_p95=self.ages.get(self.ages.len()*95/100).copied().unwrap_or(0.);
        self.build.sort_by(f64::total_cmp);self.draw.sort_by(f64::total_cmp);
        let build95=self.build[self.build.len()*95/100];let draw95=self.draw[self.draw.len()*95/100];
        let build_max=self.build.last().copied().unwrap_or(0.);let draw_max=self.draw.last().copied().unwrap_or(0.);
        let missed=self.intervals.iter().filter(|ms|**ms>25.).count();
        println!("ORB_CADENCE frames={n} fps={:.2} p50={:.2}ms p95={:.2}ms p99={:.2}ms max={:.2}ms repeated_images={}/{} gaps_over_25ms={missed} image_age_p95={age_p95:.2}ms build_p95={build95:.2}ms draw_gpu_p95={draw95:.2}ms build_max={build_max:.2}ms draw_gpu_max={draw_max:.2}ms",n as f64*1000./total,
            self.intervals[n/2],self.intervals[(n*95/100).min(n-1)],self.intervals[(n*99/100).min(n-1)],self.intervals[n-1],self.duplicates,n);
    }
}

#[cfg(test)]
mod tests {
    use super::Cadence;
    use std::time::{Duration, Instant};

    #[test]
    fn intervals_between_shown_frames_and_repeated_images_are_counted() {
        let t0 = Instant::now();
        let mut c = Cadence::default();
        c.record(t0, Some(1.0), Some(Duration::from_millis(2)));
        c.record(t0 + Duration::from_millis(16), Some(2.0), None);
        c.record(t0 + Duration::from_millis(40), Some(2.0), None);
        assert_eq!(c.intervals, [16.0, 24.0], "the first frame starts the count");
        assert_eq!(c.duplicates, 1, "the orb's image did not change");
        assert_eq!(c.ages, [2.0]);
    }
}
