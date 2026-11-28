// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A person's rhythm for the browser's own input (DevTools `Input.*`), for
//! sites that tell a script from a person: the pointer goes along a curve
//! that speeds up and slows down, longer to a small far target; keys come
//! with uneven pauses. Pure: the randomness comes from a seed.

/// A small, fast generator: the same seed gives the same moves.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    /// Seeded from the clock.
    pub fn now() -> Self {
        Self::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.as_nanos() as u64))
    }

    /// Uniform in `0..1`.
    pub fn unit(&mut self) -> f64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn between(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

/// One step of the pointer: where, and the pause before it, ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub x: f64,
    pub y: f64,
    pub wait_ms: u64,
}

/// Steps of the pointer per second.
const RATE: f64 = 60.0;

/// The way from `from` to `to`, aiming at a target `size` pixels across:
/// Fitts's law for the time, a bent curve with a little tremor, eased in
/// and out. The last step is exactly `to`.
pub fn path(from: (f64, f64), to: (f64, f64), size: f64, dice: &mut Dice) -> Vec<Step> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let dist = (dx * dx + dy * dy).sqrt();
    // Fitts: a + b·log2(D/W + 1), in ms.
    let ms = (180.0 + 110.0 * (dist / size.max(4.0) + 1.0).log2()) * dice.between(0.85, 1.2);
    let steps = ((ms / 1000.0 * RATE).round() as usize).clamp(3, 90);
    // The curve bends to one side by up to a tenth of the way.
    let bend = dice.between(-0.1, 0.1) * dist;
    let (nx, ny) = if dist > 0.0 { (-dy / dist, dx / dist) } else { (0.0, 0.0) };
    (1..=steps)
        .map(|i| {
            let t = i as f64 / steps as f64;
            let e = t * t * (3.0 - 2.0 * t);
            let arc = 4.0 * e * (1.0 - e) * bend;
            let tremor = if i == steps { 0.0 } else { dice.between(-0.6, 0.6) };
            let (x, y) = (from.0 + dx * e + nx * arc + tremor, from.1 + dy * e + ny * arc + tremor);
            Step { x, y, wait_ms: (ms / steps as f64).round() as u64 }
        })
        .collect()
}

/// The pause before each key of `text`, ms: quicker inside a word, longer
/// after a space or a punctuation mark, now and then a hesitation.
pub fn keys(text: &str, dice: &mut Dice) -> Vec<(char, u64)> {
    let mut prev = ' ';
    text.chars()
        .map(|c| {
            let mut ms = dice.between(45.0, 140.0);
            if prev == ' ' || prev.is_ascii_punctuation() {
                ms += dice.between(40.0, 160.0);
            }
            if dice.unit() < 0.04 {
                ms += dice.between(200.0, 500.0);
            }
            prev = c;
            (c, ms.round() as u64)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_ends_where_it_aims_and_takes_longer_to_a_small_far_target() {
        let mut d = Dice::new(5);
        let near = path((0.0, 0.0), (40.0, 0.0), 100.0, &mut d);
        let far = path((0.0, 0.0), (1500.0, 900.0), 12.0, &mut d);
        let last = far.last().unwrap();
        assert_eq!((last.x, last.y), (1500.0, 900.0));
        let total = |p: &[Step]| p.iter().map(|s| s.wait_ms).sum::<u64>();
        assert!(total(&far) > total(&near) * 2, "{} {}", total(&far), total(&near));
        assert!(far.len() >= 3 && far.len() <= 90);
    }

    #[test]
    fn the_same_seed_repeats_the_same_moves() {
        let a = path((10.0, 10.0), (500.0, 300.0), 20.0, &mut Dice::new(42));
        let b = path((10.0, 10.0), (500.0, 300.0), 20.0, &mut Dice::new(42));
        assert_eq!(a, b);
        let k = keys("Привет, мир", &mut Dice::new(1));
        assert_eq!(k.len(), 11);
        assert!(k.iter().all(|(_, ms)| (45..=820).contains(ms)));
    }
}
