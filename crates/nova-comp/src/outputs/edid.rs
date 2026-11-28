// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who a monitor is, from its EDID: maker, model and serial number, its
//! size, the refresh range it can vary in (FreeSync / Adaptive-Sync) and
//! what its HDMI input takes ([`super::link`]).
//! Settings follow a monitor by this identity, so a cable moved to
//! another monitor does not carry the first one's mode and scale along.

/// What the EDID's base block says about a monitor.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Identity {
    /// The maker's name, or its three-letter PNP code when unknown.
    pub make: String,
    pub model: String,
    pub serial: String,
    /// Visible area in centimetres; 0 when the EDID does not say.
    pub size_cm: (u8, u8),
    /// Vertical refresh range in Hz from the range-limits descriptor.
    pub refresh_range: Option<(u16, u16)>,
    /// Its HDMI limits and 4:2:0 modes, from the CTA-861 extension.
    pub link: super::link::Sink,
}

impl Identity {
    /// The key settings.json knows the monitor by: `Samsung Odyssey G8
    /// DEMO000001`; empty when the EDID names nothing.
    pub fn key(&self) -> String {
        [self.make.as_str(), self.model.as_str(), self.serial.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ")
    }

    /// The name people know it by: `Samsung Odyssey G8`.
    pub fn label(&self) -> String {
        [self.make.as_str(), self.model.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ")
    }

    /// The diagonal in inches, rounded; `None` when the size is unknown.
    pub fn diagonal_inches(&self) -> Option<u32> {
        let (w, h) = (self.size_cm.0 as f64, self.size_cm.1 as f64);
        (w > 0.0 && h > 0.0).then(|| ((w * w + h * h).sqrt() / 2.54).round() as u32)
    }
}

/// Makers by PNP code, for the ones people meet most.
const MAKERS: [(&str, &str); 24] = [
    ("SAM", "Samsung"),
    ("SEC", "Samsung"),
    ("DEL", "Dell"),
    ("GSM", "LG"),
    ("LGD", "LG"),
    ("ACR", "Acer"),
    ("AUS", "ASUS"),
    ("BNQ", "BenQ"),
    ("HWP", "HP"),
    ("HPN", "HP"),
    ("LEN", "Lenovo"),
    ("APP", "Apple"),
    ("AOC", "AOC"),
    ("PHL", "Philips"),
    ("VSC", "ViewSonic"),
    ("MSI", "MSI"),
    ("GBT", "Gigabyte"),
    ("ENC", "EIZO"),
    ("NEC", "NEC"),
    ("SNY", "Sony"),
    ("IVM", "iiyama"),
    ("HKC", "HKC"),
    ("XMI", "Xiaomi"),
    ("BOE", "BOE"),
];

/// The identity in an EDID; `None` when it is not one (too short, no header).
pub fn parse(edid: &[u8]) -> Option<Identity> {
    const HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
    if edid.len() < 128 || edid[..8] != HEADER {
        return None;
    }
    let id = u16::from_be_bytes([edid[8], edid[9]]);
    let letter = |shift: u16| (b'A' - 1 + ((id >> shift) & 0x1f) as u8) as char;
    let pnp: String = [letter(10), letter(5), letter(0)].iter().collect();
    let make = MAKERS.iter().find(|(code, _)| *code == pnp).map_or(pnp.clone(), |(_, name)| name.to_string());
    let mut identity = Identity { make, size_cm: (edid[21], edid[22]), link: super::link::parse(edid), ..Default::default() };
    for d in edid[54..126].as_chunks::<18>().0 {
        // Display descriptors start with three zeros; the fourth byte says which.
        if d[..3] != [0, 0, 0] {
            continue;
        }
        let text = || String::from_utf8_lossy(&d[5..18]).split('\n').next().unwrap_or("").trim().to_string();
        match d[3] {
            0xfc => identity.model = text(),
            0xff => identity.serial = text(),
            0xfd => {
                // Rate offsets: +255 Hz on the minimum and maximum when flagged.
                let (min_off, max_off) = (if d[4] & 0x01 != 0 { 255 } else { 0 }, if d[4] & 0x02 != 0 { 255 } else { 0 });
                let (min, max) = (d[5] as u16 + min_off, d[6] as u16 + max_off);
                if min > 0 && max > min {
                    identity.refresh_range = Some((min, max));
                }
            }
            _ => {}
        }
    }
    if identity.serial.is_empty() {
        let number = u32::from_le_bytes([edid[12], edid[13], edid[14], edid[15]]);
        if number != 0 && number != 0x0101_0101 {
            identity.serial = number.to_string();
        }
    }
    Some(identity)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A base block with a maker code, size, serial and descriptors.
    fn edid(pnp: &str, name: &str, serial: &str, range: Option<(u8, u8, u8)>) -> Vec<u8> {
        let mut e = vec![0u8; 128];
        e[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        let c: Vec<u16> = pnp.bytes().map(|b| (b - b'A' + 1) as u16).collect();
        e[8..10].copy_from_slice(&((c[0] << 10) | (c[1] << 5) | c[2]).to_be_bytes());
        e[21] = 70;
        e[22] = 39;
        let mut put = |slot: usize, tag: u8, text: &str| {
            let at = 54 + slot * 18;
            e[at + 3] = tag;
            let mut field = [0x20u8; 13];
            let bytes = text.as_bytes();
            field[..bytes.len()].copy_from_slice(bytes);
            if bytes.len() < 13 {
                field[bytes.len()] = b'\n';
            }
            e[at + 5..at + 18].copy_from_slice(&field);
        };
        put(1, 0xfc, name);
        if !serial.is_empty() {
            put(2, 0xff, serial);
        }
        if let Some((flags, min, max)) = range {
            let at = 54 + 3 * 18;
            e[at + 3] = 0xfd;
            e[at + 4] = flags;
            e[at + 5] = min;
            e[at + 6] = max;
        }
        e
    }

    #[test]
    fn maker_model_serial_size_and_refresh_range() {
        let id = parse(&edid("SAM", "Odyssey G8", "DEMO000001", Some((0x02, 48, 0)))).unwrap();
        assert_eq!(id.make, "Samsung");
        assert_eq!(id.model, "Odyssey G8");
        assert_eq!(id.serial, "DEMO000001");
        assert_eq!(id.key(), "Samsung Odyssey G8 DEMO000001");
        assert_eq!(id.label(), "Samsung Odyssey G8");
        assert_eq!(id.refresh_range, Some((48, 255)), "the maximum carries the +255 flag");
        assert_eq!(id.diagonal_inches(), Some(32));
    }

    #[test]
    fn unknown_makers_keep_their_code_and_the_serial_falls_back_to_the_number() {
        let mut e = edid("ZZZ", "Panel", "", Some((0, 60, 144)));
        e[12..16].copy_from_slice(&1234u32.to_le_bytes());
        let id = parse(&e).unwrap();
        assert_eq!((id.make.as_str(), id.serial.as_str()), ("ZZZ", "1234"));
        assert_eq!(id.refresh_range, Some((60, 144)));
        assert!(parse(&e[..100]).is_none());
        assert!(parse(&[0u8; 128]).is_none());
        assert_eq!(Identity::default().key(), "");
    }
}
