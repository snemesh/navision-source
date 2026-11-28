// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Appearance curves in normalised time: Fade from the approved prototype;
//! Fog keeps its 9 px start and full clearing, legible early (#1694).
pub(super) fn fade(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// (t, alpha, blur px) keys. The prototype's (0.30, 0.12) and (0.65, 0.66)
/// kept text faint for half the duration (alpha 0.5 at t = 0.524: 340 ms
/// of 650). Now it is legible (alpha 0.5) at t ≈ 0.28 and nearly sharp
/// (blur 2 px) at 0.38; the rest is the visible clearing of the last haze.
const FOG: [(f32, f32, f32); 4] = [(0.0, 0.0, 9.0), (0.18, 0.30, 5.6), (0.38, 0.72, 2.0), (1.0, 1.0, 0.0)];

pub(super) fn fog(t: f32) -> (f32, f32) {
    let keys = FOG;
    let t = t.clamp(0.0, 1.0);
    let pair = keys.windows(2).find(|p| t <= p[1].0).unwrap_or(&keys[2..]);
    let (a, z) = (pair[0], pair[1]);
    let u = (t - a.0) / (z.0 - a.0);
    let u = u * u * (3.0 - 2.0 * u);
    (a.1 + (z.1 - a.1) * u, a.2 + (z.2 - a.2) * u)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fog_keys_start_in_full_haze_and_end_sharp() {
        for (t, alpha, blur) in FOG {
            let actual = fog(t);
            assert!((actual.0 - alpha).abs() < 0.00001, "alpha at {t}: {}", actual.0);
            assert!((actual.1 - blur).abs() < 0.00001, "blur at {t}: {}", actual.1);
        }
    }

    /// #1694: the old keys reached alpha 0.5 only at t = 0.524.
    #[test]
    fn fog_is_legible_within_the_first_third() {
        let legible = (0..=1000).map(|k| k as f32 / 1000.0).find(|t| fog(*t).0 >= 0.5).unwrap();
        assert!(legible <= 0.30, "alpha 0.5 at t = {legible}");
        let clear = (0..=1000).map(|k| k as f32 / 1000.0).find(|t| fog(*t).1 <= 2.5).unwrap();
        assert!(clear <= 0.40, "blur 2.5 px at t = {clear}");
        assert!(fog(0.1).1 > 6.0, "the start is still visibly foggy");
    }

    #[test]
    fn fog_is_continuous_and_monotonic_between_keys() {
        let mut previous = fog(0.0);
        for step in 1..=1000 {
            let next = fog(step as f32 / 1000.0);
            assert!(next.0 >= previous.0 && next.1 <= previous.1);
            assert!(next.0 - previous.0 < 0.01 && previous.1 - next.1 < 0.03);
            previous = next;
        }
        assert_eq!(fade(0.0), 0.0);
        assert_eq!(fade(1.0), 1.0);
    }
}
