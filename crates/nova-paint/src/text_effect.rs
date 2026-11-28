// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Shared normalization and support of a Gaussian text effect, without shaping.
//!
//! Decision: apply the effect to a finished run, as
//! <https://www.w3.org/TR/filter-effects-1/#funcdef-filter-blur> defines it.
//! Both adapters use separable Gaussian convolution and transparent (decal)
//! edges, the approach in Skia's GPU blur:
//! <https://github.com/google/skia/blob/main/src/gpu/ganesh/GrBlurUtils.cpp>.
//! Full resolution preserves small glyphs; a two-pass kernel avoids a
//! quadratic number of samples or repeated text draws. Each changed animated
//! span costs two offscreen draws and one composite, independently of its
//! glyph count. Static text costs none of these. Shape/metrics remain intact.
//!
//! The caller owns animation timing and reduced motion. It can draw the same
//! complete run behind complementary clips, with effect/opacity only on the
//! new span. Reset both states afterwards. Clip applies to the finished blur,
//! so pixels from the complete run may contribute inside the clipped span.
//! GPU-size overflow or an unsupported GLES shader falls back to sharp text;
//! the original run is never shrunk or rasterized again for the effect.
//! Effect targets retain only the current/previous working sets, within the
//! adapters' text-sized byte budgets; there is no animation-history cache.

/// The approved effect's largest sigma, in logical pixels. Larger finite
/// inputs saturate to this supported effect; invalid inputs restore sharp text.
/// This bounds GPU convolution work by the requested visual envelope (9 px),
/// rather than by text length. Large runs are still drawn in full.
pub const MAX_BLUR: f32 = 9.0;

pub fn blur(value: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, MAX_BLUR) } else { 0.0 }
}

/// Physical sigma steps. An appearing span's blur changes every frame, and
/// each distinct sigma is another convolution (#1695); rounding to 1/4 px
/// lets neighbouring frames and spans share one, at most 1/8 px of radius
/// off: below what a frame of the fading haze shows (prior art: browsers
/// quantise blur radii for their filter caches too).
pub const SIGMA_STEP: f32 = 0.25;

/// Physical sigma and transparent border. Three deviations retain 99.7%
/// of the one dimensional Gaussian; both renderers use the same support.
pub fn support(value: f32, scale: f64) -> (f32, i32) {
    if !scale.is_finite() || scale <= 0.0 { return (0.0, 0) }
    let sigma = (blur(value) * scale as f32 / SIGMA_STEP).round() * SIGMA_STEP;
    // Avoid variance flushed to zero by GPU arithmetic for subpixel values.
    if !sigma.is_finite() || sigma * sigma < f32::MIN_POSITIVE || sigma >= i32::MAX as f32 / 6.0 { return (0.0, 0) }
    (sigma, (3.0 * sigma).ceil() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_effects_are_sharp_and_supported_values_keep_their_units() {
        for b in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, -0.0] {
            assert_eq!(blur(b), 0.0);
        }
        assert_eq!(blur(100.0), MAX_BLUR);
        assert_eq!(support(9.0, 2.0), (18.0, 54));
        assert_eq!(support(0.0, 1.5), (0.0, 0));
        assert_eq!(support(9.0, f64::NAN), (0.0, 0));
        assert_eq!(support(f32::MIN_POSITIVE, 1.0), (0.0, 0));
    }

    #[test]
    fn sigma_is_quantised_so_close_frames_share_one_convolution() {
        assert_eq!(support(4.01, 1.0), support(4.1, 1.0));
        assert_eq!(support(4.01, 1.0).0, 4.0);
        assert_eq!(support(0.1, 1.0), (0.0, 0), "a last trace of haze is sharp text");
        for k in 0..=900 {
            let b = k as f32 / 100.0;
            for scale in [1.0, 1.5, 1.75, 2.0] {
                let (sigma, pad) = support(b, scale);
                assert!((sigma - b * scale as f32).abs() <= SIGMA_STEP / 2.0 + 1e-4, "{b} at {scale}: {sigma}");
                assert_eq!(pad, (3.0 * sigma).ceil() as i32);
            }
        }
    }
}
