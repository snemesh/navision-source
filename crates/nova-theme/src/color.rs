// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use std::str::FromStr;

/// Linear-free sRGB color with straight (non-premultiplied) alpha, 0.0..=1.0.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// `0xRRGGBB`, opaque.
    pub const fn hex(v: u32) -> Self {
        Self {
            r: ((v >> 16) & 0xff) as f32 / 255.0,
            g: ((v >> 8) & 0xff) as f32 / 255.0,
            b: (v & 0xff) as f32 / 255.0,
            a: 1.0,
        }
    }

    pub const WHITE: Color = Color::rgba(1.0, 1.0, 1.0, 1.0);
    pub const TRANSPARENT: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);

    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// Premultiplied components, the form GPU blending expects.
    pub fn premultiplied(self) -> [f32; 4] {
        [self.r * self.a, self.g * self.a, self.b * self.a, self.a]
    }

    pub fn to_rgba8(self) -> [u8; 4] {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [q(self.r), q(self.g), q(self.b), q(self.a)]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseColorError {
    #[error("expected #RRGGBB, #RRGGBBAA, rgba(r,g,b,a) or color(srgb r g b / a)")]
    Format,
    #[error("component out of range")]
    Range,
}

impl FromStr for Color {
    type Err = ParseColorError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if let Some(hex) = s.strip_prefix('#') {
            let byte = |i: usize| {
                u8::from_str_radix(hex.get(i..i + 2).ok_or(ParseColorError::Format)?, 16)
                    .map(|v| v as f32 / 255.0)
                    .map_err(|_| ParseColorError::Format)
            };
            return match hex.len() {
                6 => Ok(Color::rgba(byte(0)?, byte(2)?, byte(4)?, 1.0)),
                8 => Ok(Color::rgba(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
                _ => Err(ParseColorError::Format),
            };
        }
        if let Some(inner) = s.strip_prefix("color(srgb").and_then(|r| r.strip_suffix(')')) {
            return srgb(inner);
        }
        let inner = s
            .strip_prefix("rgba(")
            .or_else(|| s.strip_prefix("rgb("))
            .and_then(|r| r.strip_suffix(')'))
            .ok_or(ParseColorError::Format)?;
        let parts: Vec<f32> = inner
            .split(',')
            .map(|p| p.trim().parse::<f32>().map_err(|_| ParseColorError::Format))
            .collect::<Result<_, _>>()?;
        let (rgb, a) = match parts.as_slice() {
            [r, g, b] => ([*r, *g, *b], 1.0),
            [r, g, b, a] => ([*r, *g, *b], *a),
            _ => return Err(ParseColorError::Format),
        };
        if rgb.iter().any(|v| !(0.0..=255.0).contains(v)) || !(0.0..=1.0).contains(&a) {
            return Err(ParseColorError::Range);
        }
        Ok(Color::rgba(rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0, a))
    }
}

/// CSS `color(srgb r g b / a)`, components 0..1: what is left inside the
/// parentheses. Values that are not whole steps of 1/255 keep their exact
/// float, as the shell drew them before they became tokens.
fn srgb(inner: &str) -> Result<Color, ParseColorError> {
    let (rgb, a) = match inner.split_once('/') {
        Some((rgb, a)) => (rgb, a.trim().parse::<f32>().map_err(|_| ParseColorError::Format)?),
        None => (inner, 1.0),
    };
    let parts: Vec<f32> = rgb.split_whitespace().map(|p| p.parse::<f32>().map_err(|_| ParseColorError::Format)).collect::<Result<_, _>>()?;
    let [r, g, b] = parts[..] else { return Err(ParseColorError::Format) };
    if [r, g, b, a].iter().any(|v| !(0.0..=1.0).contains(v)) {
        return Err(ParseColorError::Range);
    }
    Ok(Color::rgba(r, g, b, a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_css_srgb() {
        assert_eq!("color(srgb 0.07 0.08 0.14 / 0.82)".parse::<Color>().unwrap(), Color::rgba(0.07, 0.08, 0.14, 0.82));
        assert_eq!("color(srgb 1 0.5 0)".parse::<Color>().unwrap(), Color::rgba(1.0, 0.5, 0.0, 1.0));
        assert_eq!("color(srgb 1 2 0)".parse::<Color>(), Err(ParseColorError::Range));
        assert_eq!("color(srgb 1 0)".parse::<Color>(), Err(ParseColorError::Format));
    }

    #[test]
    fn parses_hex_and_rgba() {
        assert_eq!("#FF0000".parse::<Color>().unwrap(), Color::rgba(1.0, 0.0, 0.0, 1.0));
        let c: Color = "rgba(255, 255, 255, 0.5)".parse().unwrap();
        assert_eq!(c, Color::rgba(1.0, 1.0, 1.0, 0.5));
        assert_eq!("#00000080".parse::<Color>().unwrap().to_rgba8(), [0, 0, 0, 128]);
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!("blue".parse::<Color>(), Err(ParseColorError::Format));
        assert_eq!("rgba(300,0,0,1)".parse::<Color>(), Err(ParseColorError::Range));
        assert_eq!("#12345".parse::<Color>(), Err(ParseColorError::Format));
    }

    #[test]
    fn premultiplies() {
        assert_eq!(Color::rgba(1.0, 0.5, 0.0, 0.5).premultiplied(), [0.5, 0.25, 0.0, 0.5]);
    }
}
