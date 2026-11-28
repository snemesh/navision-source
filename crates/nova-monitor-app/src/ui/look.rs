// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The colours of «Мониторинг», from its mockup: a gradient for each
//! kind of reading (processor violet, graphics rose, power orange, memory
//! mint, drives sky, network cyan), one for each kind of program, and the
//! cool-warm-hot ramp of temperatures.

use nova_monitor::{disks::Drive, procs::Kind};
use nova_theme::Color;

/// A reading's gradient: light end, deep end.
pub type Pair = [Color; 2];

pub const CPU: Pair = [Color::hex(0xC3B0FF), Color::hex(0x7255D8)];
pub const GPU: Pair = [Color::hex(0xF4A3C4), Color::hex(0xD6588E)];
pub const POWER: Pair = [Color::hex(0xF9C38F), Color::hex(0xF27F3D)];
pub const MEMORY: Pair = [Color::hex(0x8FE6C0), Color::hex(0x2FA57C)];
pub const DISK: Pair = [Color::hex(0x86CDF5), Color::hex(0x3B95D6)];
pub const NET: Pair = [Color::hex(0x7FE0F7), Color::hex(0x36C9F0)];
/// What goes up: the network's upload, a drive's writes.
pub const UP: Pair = [Color::hex(0xFFD3A6), Color::hex(0xF2A77F)];
pub const TEMP: Pair = [Color::hex(0xFFC27A), Color::hex(0xF27F3D)];

pub const OK: Color = Color::hex(0x3FBF8F);
pub const WARN: Color = Color::hex(0xF2B13D);
pub const BAD: Color = Color::hex(0xEF6A7E);

/// The colour a kind of program wears in lists and charts.
pub fn kind(k: Kind) -> Pair {
    match k {
        Kind::Agent => [Color::hex(0x8BE4FA), Color::hex(0x36C9F0)],
        Kind::App => [Color::hex(0xF8C9A8), Color::hex(0xF2A77F)],
        Kind::Nova => [Color::hex(0xC9B8FA), Color::hex(0xA890F2)],
        Kind::System => [Color::hex(0xB7BCCB), Color::hex(0x8C93A6)],
    }
}

/// What a kind is called, one program («агент») and in a filter («Агенты»).
pub fn kind_name(k: Kind) -> (&'static str, &'static str) {
    match k {
        Kind::Agent => ("агент", "Агенты"),
        Kind::App => ("программа", "Программы"),
        Kind::Nova => ("NovaOS", "NovaOS"),
        Kind::System => ("система", "Система"),
    }
}

/// The colour of a temperature `c` against its `warn` and `crit` marks:
/// cool below two thirds of the way to warm, then warm, then hot.
pub fn temp(c: f32, warn: f32, crit: f32) -> Color {
    if c >= crit {
        BAD
    } else if c >= warn {
        WARN
    } else if c >= warn * 0.8 {
        Color::hex(0xF9C38F)
    } else {
        Color::hex(0x7FD7B8)
    }
}

/// The colour of a share used up (a drive, memory): calm, then warm, then full.
pub fn fullness(share: f32) -> Pair {
    if share >= 0.95 {
        [Color::hex(0xF7A1AE), BAD]
    } else if share >= 0.85 {
        [Color::hex(0xFFD58A), WARN]
    } else {
        DISK
    }
}

/// Distinct colours for the busiest programs of a chart, in turn.
pub const SERIES: [Color; 6] = [
    Color::hex(0x9B82F0),
    Color::hex(0x36C9F0),
    Color::hex(0xF2A77F),
    Color::hex(0xE77BA8),
    Color::hex(0x5FD3A2),
    Color::hex(0xF2C94C),
];

/// The drive's model, or its kernel name when it does not say one (a virtual disk).
pub fn drive_name(d: &Drive) -> String {
    match d.model.trim() {
        "" => format!("Диск {}", d.name),
        model => model.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperatures_warm_up_toward_their_marks() {
        assert_eq!(temp(40.0, 80.0, 95.0), Color::hex(0x7FD7B8));
        assert_eq!(temp(70.0, 80.0, 95.0), Color::hex(0xF9C38F));
        assert_eq!(temp(85.0, 80.0, 95.0), WARN);
        assert_eq!(temp(96.0, 80.0, 95.0), BAD);
        assert_eq!(fullness(0.5), DISK);
        assert_eq!(fullness(0.97)[1], BAD);
    }
}
