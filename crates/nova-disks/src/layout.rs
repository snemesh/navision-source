// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The capacity bar of a drive: its partitions and the free space between
//! them, in disk order, as a pure function of sizes and offsets.

use crate::model::{Drive, TableKind};

pub const MIB: u64 = 1 << 20;

/// Free space smaller than this is not shown: no partition fits there.
pub const MIN_FREE: u64 = MIB;

/// Free space at the head or tail of a disk smaller than this is the
/// table's and alignment's slack, not room anyone asked for.
pub const EDGE_SLACK: u64 = 4 * MIB;

/// Kept clear at the end of a disk for the backup GPT (33 sectors of up to
/// 4 KiB), so free space is never offered over it.
pub const TAIL_RESERVE: u64 = 33 * 4096;

/// The boot record (EBR) of a logical partition takes the MiB right before
/// its data: libfdisk puts it at `start - first_lba` (`dos.c`, `add_partition`),
/// and `first_lba` is 2048 sectors with optimal alignment. Checked on a loop
/// device: logical partitions at 30 MiB keep their EBR at 29 MiB.
pub const BOOT_RECORD: u64 = MIB;

/// Where an MBR table stops addressing: its LBAs are 32-bit, 2 TiB with
/// 512-byte sectors (libfdisk caps a DOS partition's last sector at
/// `UINT_MAX`, `get_disk_ranges`), so no partition there ends past it.
pub const MBR_LIMIT: u64 = (u32::MAX as u64 + 1) * 512;

/// The primary partitions an MBR table holds, the extended one among them.
pub const MBR_PRIMARIES: usize = 4;

/// A partition as the layout sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub offset: u64,
    pub size: u64,
    /// An MBR extended partition.
    pub container: bool,
    /// A logical partition inside an extended one.
    pub contained: bool,
}

impl Span {
    pub fn new(offset: u64, size: u64) -> Span {
        Span { offset, size, ..Span::default() }
    }

    fn end(&self) -> u64 {
        self.offset.saturating_add(self.size)
    }

    /// Where the room this partition takes begins: its offset, a logical
    /// one's boot record before it included. Free space before it — room
    /// for a new partition and for the one before it to grow — ends here,
    /// so creating and growing stop at the same place.
    pub fn claimed_from(&self) -> u64 {
        if self.contained {
            self.offset.saturating_sub(BOOT_RECORD)
        } else {
            self.offset
        }
    }
}

/// What a piece of the bar is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece {
    /// The partition at this index of the input (of `Drive::volumes` for
    /// [`drive_segments`]).
    Part(usize),
    /// Room for a new partition, already aligned to 1 MiB: pass its offset
    /// and size to `Op::CreatePartition` as they are.
    Free,
    /// A disk without a partition table and nothing on it.
    Unallocated,
}

/// One piece of the bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub piece: Piece,
    pub offset: u64,
    pub size: u64,
    /// The logical partitions and free space inside an extended partition.
    pub inner: Vec<Segment>,
}

impl Segment {
    fn leaf(piece: Piece, offset: u64, size: u64) -> Segment {
        Segment { piece, offset, size, inner: Vec::new() }
    }

    /// Fraction of `total` where the segment starts and how much it takes,
    /// for drawing.
    pub fn share(&self, total: u64) -> (f64, f64) {
        if total == 0 {
            return (0.0, 0.0);
        }
        (self.offset as f64 / total as f64, self.size as f64 / total as f64)
    }
}

/// The segments of a disk of `disk` bytes with partitions `parts` (in any
/// order): the top-level partitions and the free space between them. Free
/// space is aligned to 1 MiB, starts no sooner than 1 MiB (the table and
/// alignment at the head), stays clear of the backup GPT at the tail and is
/// dropped when under [`MIN_FREE`] (under [`EDGE_SLACK`] at the head and
/// the tail). Logical partitions go to the `inner` of
/// their extended partition, with the free space there: it starts
/// [`BOOT_RECORD`] after what precedes it (the new partition's boot record)
/// and ends at the boot record of the logical partition that follows.
pub fn segments(disk: u64, parts: &[Span]) -> Vec<Segment> {
    segments_by(disk, disk.saturating_sub(TAIL_RESERVE), parts)
}

/// [`segments`] with the top-level free space ending by `limit`.
fn segments_by(disk: u64, limit: u64, parts: &[Span]) -> Vec<Segment> {
    let top: Vec<usize> = (0..parts.len()).filter(|&i| !parts[i].contained).collect();
    let mut out = fill(parts, &top, (0, disk), limit, 0, EDGE_SLACK);
    for seg in &mut out {
        let Piece::Part(i) = seg.piece else { continue };
        if !parts[i].container {
            continue;
        }
        let (start, end) = (parts[i].offset, parts[i].end());
        let inner: Vec<usize> = (0..parts.len()).filter(|&j| parts[j].contained && parts[j].offset >= start && parts[j].offset < end).collect();
        seg.inner = fill(parts, &inner, (start, end), end, BOOT_RECORD, MIN_FREE);
    }
    out
}

/// Partitions `idx` of `parts` in offset order within `[start, end)`, with
/// the free space between them; free space ends by `limit` and before what
/// the next partition claims ([`Span::claimed_from`]), and starts `lead`
/// bytes in, for the boot record of a partition made there; the first and
/// last free space must be at least `edge`.
fn fill(parts: &[Span], idx: &[usize], (start, end): (u64, u64), limit: u64, lead: u64, edge: u64) -> Vec<Segment> {
    let mut idx = idx.to_vec();
    idx.sort_by_key(|&i| (parts[i].offset, parts[i].size));
    let mut out = Vec::new();
    let mut cursor = start;
    for (n, i) in idx.iter().enumerate() {
        let p = parts[*i];
        free(&mut out, cursor, p.claimed_from().min(limit), lead, if n == 0 { edge } else { MIN_FREE });
        out.push(Segment::leaf(Piece::Part(*i), p.offset, p.size));
        cursor = cursor.max(p.end());
    }
    free(&mut out, cursor, end.min(limit), lead, edge);
    out
}

/// Pushes the aligned free space of `[from, to)`, when at least `min`.
fn free(out: &mut Vec<Segment>, from: u64, to: u64, lead: u64, min: u64) {
    let start = align_up(from.max(MIB)).saturating_add(lead);
    let end = align_down(to);
    if end > start && end - start >= min {
        out.push(Segment::leaf(Piece::Free, start, end - start));
    }
}

fn align_up(x: u64) -> u64 {
    x.div_ceil(MIB).saturating_mul(MIB)
}

fn align_down(x: u64) -> u64 {
    x / MIB * MIB
}

/// The bar of a drive: its partitions and free space; the whole disk as one
/// segment when it has no table (its volume, or [`Piece::Unallocated`]).
/// On MBR free space stops at [`MBR_LIMIT`], and with all
/// [`MBR_PRIMARIES`] taken only an extended partition's inside has room
/// for a new one.
pub fn drive_segments(drive: &Drive) -> Vec<Segment> {
    let mut segs = drive_room(drive);
    let dos = drive.table == Some(TableKind::Dos);
    if dos && segs.iter().filter(|s| matches!(s.piece, Piece::Part(_))).count() >= MBR_PRIMARIES {
        segs.retain(|s| s.piece != Piece::Free);
    }
    segs
}

/// [`drive_segments`] with the free space beside the partitions kept even
/// when no new one fits there: the room a partition may grow into.
pub(crate) fn drive_room(drive: &Drive) -> Vec<Segment> {
    if drive.table.is_none() {
        return match drive.volumes.first() {
            Some(_) => vec![Segment::leaf(Piece::Part(0), 0, drive.size)],
            None => vec![Segment::leaf(Piece::Unallocated, 0, drive.size)],
        };
    }
    let spans: Vec<Span> = drive
        .volumes
        .iter()
        .map(|v| match &v.partition {
            Some(p) => Span { offset: p.offset, size: p.size, container: p.container, contained: p.contained },
            // Not a partition: nothing to place, keep the indices in step.
            None => Span { offset: drive.size, size: 0, container: false, contained: true },
        })
        .collect();
    let mut limit = drive.size.saturating_sub(TAIL_RESERVE);
    if drive.table == Some(TableKind::Dos) {
        limit = limit.min(MBR_LIMIT);
    }
    segments_by(drive.size, limit, &spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Partition, TableKind, Volume};

    const GIB: u64 = 1 << 30;

    fn pieces(segs: &[Segment]) -> Vec<(Piece, u64, u64)> {
        segs.iter().map(|s| (s.piece, s.offset, s.size)).collect()
    }

    #[test]
    fn system_nvme_has_no_free_space() {
        // nvme0n1 on the server: efi, boot, LVM, 1 MiB head, ~1 MiB tail.
        let disk = 2_048_408_248_320;
        let parts = [Span::new(1_048_576, 1_127_219_200), Span::new(1_128_267_776, 2_147_483_648), Span::new(3_275_751_424, 2_045_131_096_064)];
        let segs = segments(disk, &parts);
        assert_eq!(pieces(&segs).iter().map(|p| p.0).collect::<Vec<_>>(), [Piece::Part(0), Piece::Part(1), Piece::Part(2)]);
    }

    #[test]
    fn order_follows_offsets_not_input() {
        let parts = [Span::new(10 * GIB, GIB), Span::new(MIB, GIB)];
        let segs = segments(20 * GIB, &parts);
        assert_eq!(
            pieces(&segs),
            [(Piece::Part(1), MIB, GIB), (Piece::Free, MIB + GIB, 9 * GIB - MIB), (Piece::Part(0), 10 * GIB, GIB), (Piece::Free, 11 * GIB, 9 * GIB - MIB)]
        );
    }

    #[test]
    fn empty_table_is_one_aligned_free_segment() {
        let disk = 2_000_398_934_016; // WD_BLACK SN7100, not a whole number of MiB
        let segs = segments(disk, &[]);
        assert_eq!(segs.len(), 1);
        let s = &segs[0];
        assert_eq!(s.piece, Piece::Free);
        assert_eq!(s.offset, MIB);
        assert_eq!(s.offset % MIB, 0);
        assert_eq!((s.offset + s.size) % MIB, 0);
        assert!(s.offset + s.size <= disk - TAIL_RESERVE);
        assert!(disk - (s.offset + s.size) < 2 * MIB);
    }

    #[test]
    fn small_gaps_are_dropped() {
        // sdb (made by macOS): EFI at 20 KiB, APFS right after with 20 KiB slack.
        let parts = [Span::new(20_480, 209_715_200), Span::new(209_735_680, 119_824_367_616)];
        let segs = segments(120_034_123_776, &parts);
        assert_eq!(pieces(&segs).iter().map(|p| p.0).collect::<Vec<_>>(), [Piece::Part(0), Piece::Part(1)]);
        // A gap of exactly 1 MiB between aligned partitions is room for one.
        let parts = [Span::new(MIB, GIB), Span::new(GIB + 2 * MIB, GIB)];
        let segs = segments(4 * GIB, &parts);
        assert_eq!(segs[1], Segment::leaf(Piece::Free, GIB + MIB, MIB));
        // Half a MiB is not.
        let parts = [Span::new(MIB, GIB), Span::new(GIB + MIB + MIB / 2, GIB)];
        assert_eq!(segments(4 * GIB, &parts).iter().filter(|s| s.piece == Piece::Free).count(), 1);
    }

    #[test]
    fn unaligned_gap_shrinks_to_its_aligned_part() {
        let parts = [Span::new(MIB, GIB + 300), Span::new(GIB + 5 * MIB + 7, GIB)];
        let segs = segments(3 * GIB, &parts);
        assert_eq!(segs[1], Segment::leaf(Piece::Free, GIB + 2 * MIB, 3 * MIB));
    }

    #[test]
    fn overlapping_partitions_do_not_make_negative_space() {
        let parts = [Span::new(MIB, 2 * GIB), Span::new(GIB, GIB / 2)];
        let segs = segments(3 * GIB, &parts);
        assert_eq!(segs.iter().filter(|s| s.piece == Piece::Free).map(|s| s.offset).collect::<Vec<_>>(), [2 * GIB + MIB]);
    }

    #[test]
    fn logical_partitions_nest_in_the_extended_one() {
        let ext = Span { offset: GIB, size: 4 * GIB, container: true, contained: false };
        let l1 = Span { offset: GIB + MIB, size: GIB, container: false, contained: true };
        let l2 = Span { offset: 3 * GIB, size: GIB, container: false, contained: true };
        let segs = segments(8 * GIB, &[Span::new(MIB, GIB - MIB), ext, l1, l2]);
        assert_eq!(pieces(&segs), [(Piece::Part(0), MIB, GIB - MIB), (Piece::Part(1), GIB, 4 * GIB), (Piece::Free, 5 * GIB, 3 * GIB - MIB)]);
        let inner = pieces(&segs[1].inner);
        assert_eq!(
            inner,
            [
                (Piece::Part(2), GIB + MIB, GIB),
                // After l1 and a MiB for the new partition's boot
                // record, up to l2's boot record in the MiB before it.
                (Piece::Free, 2 * GIB + 2 * MIB, GIB - 3 * MIB),
                (Piece::Part(3), 3 * GIB, GIB),
                (Piece::Free, 4 * GIB + MIB, GIB - MIB),
            ]
        );
    }

    #[test]
    fn free_space_in_the_extended_one_stays_off_the_next_boot_record() {
        // The loop device check: extended 1 MiB + 62 MiB, logical 5 at 2 MiB
        // and logical 6 at 30 MiB (10 MiB each; its EBR at 29 MiB). udisks
        // refused 13 MiB + 17 MiB with ENOSPC and made 13 MiB + 16 MiB.
        let ext = Span { offset: MIB, size: 62 * MIB, container: true, contained: false };
        let l5 = Span { offset: 2 * MIB, size: 10 * MIB, container: false, contained: true };
        let l6 = Span { offset: 30 * MIB, size: 10 * MIB, container: false, contained: true };
        let segs = segments(64 * MIB, &[ext, l5, l6]);
        let inner = pieces(&segs[0].inner);
        assert_eq!(inner[1], (Piece::Free, 13 * MIB, 16 * MIB));
        // Whatever the gaps, free space never reaches a following logical
        // partition's boot record.
        for gap in [0, 1, MIB / 2, MIB, MIB + 1, 2 * MIB, 3 * MIB - 1, 3 * MIB, 7 * MIB + 5] {
            let l6 = Span { offset: 12 * MIB + gap, ..l6 };
            let segs = segments(64 * MIB, &[ext, l5, l6]);
            for (n, s) in segs[0].inner.iter().enumerate() {
                if s.piece != Piece::Free {
                    continue;
                }
                assert!(s.offset >= MIB + BOOT_RECORD && s.offset % MIB == 0 && s.size >= MIN_FREE, "gap {gap}: {s:?}");
                if let Some(Segment { piece: Piece::Part(k), .. }) = segs[0].inner.get(n + 1) {
                    let next = [ext, l5, l6][*k];
                    assert!(s.offset + s.size <= next.offset - BOOT_RECORD, "gap {gap}: {s:?} runs into {next:?}");
                }
            }
        }
    }

    #[test]
    fn edge_slack_is_not_free_space() {
        // A partition ending 3 MiB short of the end: slack, not room.
        let disk = 10 * GIB;
        assert_eq!(segments(disk, &[Span::new(MIB, disk - 4 * MIB)]).len(), 1);
        // 3 MiB before the first partition: also slack; between two, room.
        assert_eq!(segments(disk, &[Span::new(4 * MIB, disk - 8 * MIB)]).len(), 1);
        let parts = [Span::new(MIB, GIB), Span::new(GIB + 4 * MIB, GIB)];
        assert_eq!(segments(disk, &parts)[1], Segment::leaf(Piece::Free, GIB + MIB, 3 * MIB));
        // 8 MiB at the tail is.
        let segs = segments(disk, &[Span::new(MIB, disk - 9 * MIB)]);
        assert_eq!(segs[1].piece, Piece::Free);
    }

    #[test]
    fn tiny_disk_has_nothing_free() {
        assert!(segments(MIB, &[]).is_empty());
        assert!(segments(0, &[]).is_empty());
    }

    #[test]
    fn drives_without_a_table() {
        let mut d = Drive { size: 16 * GIB, ..Drive::default() };
        assert_eq!(pieces(&drive_segments(&d)), [(Piece::Unallocated, 0, 16 * GIB)]);
        d.volumes.push(Volume::default());
        assert_eq!(pieces(&drive_segments(&d)), [(Piece::Part(0), 0, 16 * GIB)]);
        d.table = Some(TableKind::Gpt);
        d.volumes[0].partition = Some(Partition { offset: MIB, size: GIB, ..Partition::default() });
        assert_eq!(pieces(&drive_segments(&d))[0], (Piece::Part(0), MIB, GIB));
        let (at, len) = drive_segments(&d)[0].share(16 * GIB);
        assert!(at > 0.0 && (len - 1.0 / 16.0).abs() < 1e-9);
    }

    fn mbr(size: u64, parts: &[(u64, u64, bool, bool)]) -> Drive {
        let volumes = parts
            .iter()
            .enumerate()
            .map(|(n, &(offset, size, container, contained))| Volume {
                size,
                partition: Some(Partition { number: n as u32 + 1, offset, size, container, contained, ..Partition::default() }),
                ..Volume::default()
            })
            .collect();
        Drive { size, table: Some(TableKind::Dos), volumes, ..Drive::default() }
    }

    /// MBR addresses 2 TiB: free space on a bigger MBR disk ends there,
    /// while on GPT it goes on to the tail.
    #[test]
    fn mbr_free_space_ends_at_2_tib() {
        let tb16 = 16_000_000_000_000;
        let mut d = mbr(tb16, &[]);
        assert_eq!(pieces(&drive_segments(&d)), [(Piece::Free, MIB, MBR_LIMIT - MIB)]);
        d.volumes = mbr(tb16, &[(MIB, GIB, false, false)]).volumes;
        assert_eq!(pieces(&drive_segments(&d))[1], (Piece::Free, MIB + GIB, MBR_LIMIT - MIB - GIB));
        d.table = Some(TableKind::Gpt);
        let tail = drive_segments(&d)[1].clone();
        assert!(tail.offset + tail.size > MBR_LIMIT);
        // An MBR disk under 2 TiB keeps its tail.
        let small = mbr(100 * GIB, &[]);
        assert_eq!(pieces(&drive_segments(&small)), [(Piece::Free, MIB, align_down(100 * GIB - TAIL_RESERVE) - MIB)]);
    }

    /// Four primaries fill an MBR table: the gaps between them are no room
    /// for a fifth, but still the room a partition grows into.
    #[test]
    fn mbr_with_four_primaries_offers_no_free_space() {
        let d = mbr(100 * GIB, &[(MIB, GIB, false, false), (10 * GIB, GIB, false, false), (20 * GIB, GIB, false, false), (30 * GIB, GIB, false, false)]);
        assert!(drive_segments(&d).iter().all(|s| s.piece != Piece::Free), "{:?}", pieces(&drive_segments(&d)));
        assert_eq!(drive_room(&d).iter().filter(|s| s.piece == Piece::Free).count(), 4);
        // Three: a fourth fits.
        let three = mbr(100 * GIB, &[(MIB, GIB, false, false), (10 * GIB, GIB, false, false), (20 * GIB, GIB, false, false)]);
        assert_eq!(drive_segments(&three).iter().filter(|s| s.piece == Piece::Free).count(), 3);
    }

    /// With three primaries and an extended one, free space inside the
    /// extended partition still takes a logical partition.
    #[test]
    fn mbr_full_of_primaries_keeps_room_for_logical_ones() {
        let primary = |at: u64| (at, GIB, false, false);
        let parts = [primary(MIB), primary(10 * GIB), primary(20 * GIB), (30 * GIB, 20 * GIB, true, false), (31 * GIB, GIB, false, true)];
        let segs = drive_segments(&mbr(100 * GIB, &parts));
        assert!(segs.iter().all(|s| s.piece != Piece::Free));
        let ext = segs.iter().find(|s| s.piece == Piece::Part(3)).unwrap();
        assert_eq!(ext.inner.iter().filter(|s| s.piece == Piece::Free).count(), 2, "{:?}", pieces(&ext.inner));
    }
}
