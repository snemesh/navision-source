// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window calls drives and volumes and what they hold: a
//! partition's name, the filesystem that lies inside it (through LVM and
//! LUKS), its kind for colours and how full the drive is.

use nova_disks::{parttype, Connection, Content, Drive, Rotation, Snapshot, Volume};

/// What a drive is, for its round icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Nvme,
    Hdd,
    Ssd,
    /// USB sticks and disks, memory cards.
    Usb,
    /// A disk image attached as a loop device.
    Image,
}

pub fn kind(d: &Drive) -> Kind {
    match (d.connection, d.rotation) {
        (Connection::Nvme, _) => Kind::Nvme,
        (Connection::Usb | Connection::Card, _) => Kind::Usb,
        (_, Rotation::Spinning(_)) => Kind::Hdd,
        _ if d.removable => Kind::Usb,
        _ => Kind::Ssd,
    }
}

/// What a volume holds, as the colours and badges know it: `ext4`, `vfat`,
/// `lvm`, `luks`…; empty for nothing.
pub fn content_kind(v: &Volume) -> String {
    match &v.content {
        Content::Filesystem { kind, .. } => kind.clone(),
        Content::Swap { .. } => "swap".into(),
        Content::Encrypted(_) => "luks".into(),
        Content::LvmMember => "lvm".into(),
        Content::RaidMember(k) => k.clone(),
        Content::Other(_, t) => t.clone(),
        Content::Empty => String::new(),
    }
}

/// The volume whose filesystem `v` carries: `v` itself, or what is built
/// on it when that is one device (the LV on an LVM partition, the
/// cleartext of unlocked LUKS), however deep.
pub fn inner<'a>(snap: &'a Snapshot, v: &'a Volume) -> &'a Volume {
    let mut at = v;
    for _ in 0..8 {
        match at.holders.as_slice() {
            [one] => match snap.volume(one) {
                Some(next) => at = next,
                None => break,
            },
            _ => break,
        }
    }
    at
}

/// How a partition is called on its plate: its label, else what it is
/// for (EFI, boot, LVM, LUKS, swap), else its GPT name, else its type.
pub fn part_name(v: &Volume) -> String {
    if !v.label.trim().is_empty() {
        return v.label.trim().to_string();
    }
    let kind = v.partition.as_ref().map(|p| p.kind.as_str()).unwrap_or("");
    if kind.eq_ignore_ascii_case(parttype::EFI_SYSTEM) || v.mount_points.iter().any(|m| m == "/boot/efi" || m == "/efi") {
        return "EFI".into();
    }
    if v.mount_points.iter().any(|m| m == "/boot") {
        return "boot".into();
    }
    match &v.content {
        Content::LvmMember => return "LVM".into(),
        Content::Encrypted(_) => return "LUKS".into(),
        Content::Swap { .. } => return "swap".into(),
        _ => {}
    }
    if let Some(p) = v.partition.as_ref().filter(|p| !p.name.trim().is_empty() && p.name != "primary") {
        return p.name.trim().to_string();
    }
    if let Some(name) = parttype::name(kind).filter(|n| !n.starts_with("Linux")) {
        return name.to_string();
    }
    match v.partition.as_ref() {
        Some(p) => format!("Раздел {}", p.number),
        None => v.device.trim_start_matches("/dev/").to_string(),
    }
}

/// A volume built on a partition (an LVM logical volume, LUKS cleartext):
/// its own name, `ubuntu-lv` for `/dev/ubuntu-vg/ubuntu-lv`.
pub fn volume_name(v: &Volume) -> String {
    if !v.label.trim().is_empty() {
        return v.label.trim().to_string();
    }
    let path = if v.preferred.is_empty() { &v.device } else { &v.preferred };
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// The group the holders of a partition belong to, for the tag left of
/// their bar: the volume group of LVM (`ubuntu-vg`), else «LUKS».
pub fn group_tag(snap: &Snapshot, part: &Volume) -> String {
    if let Content::Encrypted(_) = part.content {
        return "LUKS".into();
    }
    let vg = part.holders.iter().filter_map(|h| snap.volume(h)).find_map(|v| {
        let p = v.preferred.strip_prefix("/dev/mapper/").map(|m| m.split('-').next().unwrap_or(m).to_string());
        p.or_else(|| v.preferred.strip_prefix("/dev/").and_then(|r| r.split('/').next()).map(str::to_string))
    });
    vg.unwrap_or_else(|| "LVM".into())
}

/// The partition type for the card's «Раздел» line: «3 · Linux LVM».
pub fn part_line(v: &Volume) -> String {
    let Some(p) = &v.partition else { return "весь диск".into() };
    let kind = match (&v.content, parttype::name(&p.kind)) {
        (Content::LvmMember, _) => "Linux LVM",
        (_, Some(name)) => name,
        _ => "неизвестный тип",
    };
    format!("{} · {kind}", p.number)
}

/// How full a drive is: bytes used and the size of every mounted
/// filesystem on it (through LVM and LUKS); `None` when nothing is mounted.
pub fn usage(snap: &Snapshot, d: &Drive) -> Option<(u64, u64)> {
    let mut known = None::<(u64, u64)>;
    for v in &d.volumes {
        let fs = inner(snap, v);
        if let Some(u) = fs.usage.filter(|_| fs.is_mounted()) {
            let (used, total) = known.unwrap_or((0, 0));
            known = Some((used + u.used(), total + u.total));
        }
    }
    known.filter(|&(_, total)| total > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;

    #[test]
    fn the_server_reads_like_the_mockup() {
        let s = server();
        let names: Vec<String> = s.drives[0].volumes.iter().map(part_name).collect();
        assert_eq!(names, ["EFI", "boot", "LVM"]);
        let pv = &s.drives[0].volumes[2];
        let lv = inner(&s, pv);
        assert_eq!((volume_name(lv), lv.mount_points[0].as_str()), ("ubuntu-lv".into(), "/"));
        assert_eq!(group_tag(&s, pv), "ubuntu-vg");
        assert_eq!(part_line(pv), "3 · Linux LVM");
        assert_eq!(content_kind(pv), "lvm");
        assert_eq!(part_name(&s.drives[1].volumes[0]), "ServerData");
        assert_eq!(part_name(&s.drives[2].volumes[1]), "Apple APFS");
        assert_eq!([kind(&s.drives[0]), kind(&s.drives[1]), kind(&s.drives[2])], [Kind::Nvme, Kind::Hdd, Kind::Ssd]);
    }

    #[test]
    fn usage_counts_what_is_mounted_through_lvm() {
        let s = server();
        let (used, total) = usage(&s, &s.drives[0]).unwrap();
        assert!(total > 2_000_000_000_000 && used > 61_000_000_000, "the root LV counts");
        assert!(usage(&s, &s.drives[2]).is_none(), "nothing mounted on the Mac disk");
        assert!(usage(&s, &s.drives[3]).is_none());
    }
}
