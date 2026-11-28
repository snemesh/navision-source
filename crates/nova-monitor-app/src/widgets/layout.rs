// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which widgets are on the desktop, how big and where: kept in
//! `~/.config/nova/monitor-widgets.json`, read once at the start and
//! written whole (`nova_paths::file::write_atomic`) on a worker thread
//! after each change. A new widget takes the first free place of the
//! grid ([`Cells`]) from the top-left, clear of the top bar and the Dock;
//! a dragged one lands on a cell of it.

use super::cells::Cells;
use nova_anim::RectF;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What a widget shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Cpu,
    Gpu,
    Power,
    Memory,
    Net,
    Temps,
    Busiest,
    Disks,
    Journal,
    // The bright ones (`super::vivid`), each drawn its own way.
    Pulse,
    Cores,
    Wave,
    Gauge,
    Fans,
    Liquid,
    Clock,
    Agents,
    Week,
    Rings,
    Memmap,
}

impl Kind {
    pub const ALL: [Kind; 20] = [
        Kind::Cpu,
        Kind::Gpu,
        Kind::Power,
        Kind::Memory,
        Kind::Net,
        Kind::Temps,
        Kind::Busiest,
        Kind::Disks,
        Kind::Journal,
        Kind::Pulse,
        Kind::Cores,
        Kind::Wave,
        Kind::Gauge,
        Kind::Fans,
        Kind::Liquid,
        Kind::Clock,
        Kind::Agents,
        Kind::Week,
        Kind::Rings,
        Kind::Memmap,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Cpu => "Процессор",
            Kind::Gpu => "Графика",
            Kind::Power => "Энергия",
            Kind::Memory => "Память",
            Kind::Net => "Сеть",
            Kind::Temps => "Температуры",
            Kind::Busiest => "Самые занятые",
            Kind::Disks => "Диски",
            Kind::Journal => "Журнал",
            Kind::Pulse => "Пульс системы",
            Kind::Cores => "Ядра",
            Kind::Wave => "Сеть · волна",
            Kind::Gauge => "Температура",
            Kind::Fans => "Вентиляторы",
            Kind::Liquid => "Энергия · шар",
            Kind::Clock => "Работает",
            Kind::Agents => "Агенты",
            Kind::Week => "Нагрузка за неделю",
            Kind::Rings => "Диски · кольца",
            Kind::Memmap => "Кто занял память",
        }
    }

    /// What the gallery says it shows.
    pub fn about(self) -> &'static str {
        match self {
            Kind::Cpu => "загрузка, температура, минута",
            Kind::Gpu => "загрузка и температура",
            Kind::Power => "ватты процессора и их минута",
            Kind::Memory => "занято, кэш, подкачка",
            Kind::Net => "загрузка и отдача",
            Kind::Temps => "все датчики",
            Kind::Busiest => "программы, что едят больше всех",
            Kind::Disks => "место и скорость дисков",
            Kind::Journal => "ошибки и предупреждения за сутки",
            Kind::Pulse => "четыре кольца: процессор, графика, память, ватты",
            Kind::Cores => "столбик на каждый поток",
            Kind::Wave => "приём сверху, отдача снизу",
            Kind::Gauge => "спидометр процессора",
            Kind::Fans => "крутятся с их скоростью",
            Kind::Liquid => "ватты уровнем жидкости",
            Kind::Clock => "часы и сколько машина работает",
            Kind::Agents => "кто из агентов работает",
            Kind::Week => "по часам, пока машина работала",
            Kind::Rings => "кольцо на каждый диск",
            Kind::Memmap => "плитки программ по памяти",
        }
    }

    /// The sizes it comes in; the first is the one it comes from the gallery in.
    pub fn sizes(self) -> &'static [Size] {
        match self {
            Kind::Cpu | Kind::Gpu | Kind::Power | Kind::Memory => &[Size::S, Size::M, Size::L],
            Kind::Busiest => &[Size::L, Size::S, Size::M],
            Kind::Net | Kind::Temps | Kind::Disks | Kind::Journal => &[Size::M, Size::S, Size::L],
            Kind::Pulse | Kind::Agents => &[Size::L, Size::M],
            Kind::Cores | Kind::Wave => &[Size::M, Size::L, Size::W],
            Kind::Gauge | Kind::Liquid | Kind::Clock => &[Size::S],
            Kind::Fans => &[Size::S, Size::M],
            Kind::Week => &[Size::W, Size::L],
            Kind::Rings => &[Size::M, Size::W],
            Kind::Memmap => &[Size::M, Size::L],
        }
    }

    /// Drawn its own way (`super::vivid`), not as a reading with a chart and rows.
    pub fn vivid(self) -> bool {
        !matches!(self, Kind::Cpu | Kind::Gpu | Kind::Power | Kind::Memory | Kind::Net | Kind::Temps | Kind::Busiest | Kind::Disks | Kind::Journal)
    }

    /// The size it comes in from the gallery.
    pub fn first_size(self) -> Size {
        self.sizes()[0]
    }

    /// «Мониторинг»'s arguments to open on what it shows.
    pub fn opens(self) -> &'static [&'static str] {
        match self {
            Kind::Busiest | Kind::Agents | Kind::Memmap => &["--processes"],
            _ => &["--overview"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Size {
    S,
    M,
    L,
    /// Wide: four cells in a row.
    W,
}

impl Size {
    /// Logical px: a cell, two cells wide, two by two (as in the mockup), four wide.
    pub fn px(self) -> (f32, f32) {
        match self {
            Size::S => (CELL, CELL),
            Size::M => (2.0 * CELL + GAP, CELL),
            Size::L => (2.0 * CELL + GAP, 2.0 * CELL + GAP),
            Size::W => (4.0 * CELL + 3.0 * GAP, CELL),
        }
    }

    pub fn letter(self) -> &'static str {
        match self {
            Size::S => "S",
            Size::M => "M",
            Size::L => "L",
            Size::W => "W",
        }
    }
}

/// A grid cell and the gap between cells, logical px.
pub const CELL: f32 = 180.0;
pub const GAP: f32 = 16.0;
/// Room kept free at the edges: the top bar above, the Dock below.
pub const TOP: f32 = 72.0;
pub const BOTTOM: f32 = 110.0;
pub const SIDE: f32 = 32.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub kind: Kind,
    pub size: Size,
    /// Its top-left corner on the output, logical px.
    pub x: f32,
    pub y: f32,
}

impl Placed {
    pub fn rect(&self) -> RectF {
        let (w, h) = self.size.px();
        RectF::new(self.x, self.y, w, h)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    #[serde(default)]
    pub widgets: Vec<Placed>,
    /// Where the gallery was moved to: its left edge, logical px; none,
    /// at the right edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gallery_x: Option<f32>,
}

pub fn path() -> PathBuf {
    nova_paths::xdg::nova_config("monitor-widgets.json")
}

impl Layout {
    /// The saved layout; none saved or unreadable: empty.
    pub fn load() -> Layout {
        std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn has(&self, kind: Kind) -> bool {
        self.widgets.iter().any(|w| w.kind == kind)
    }

    /// `kind` at its first size, in the first free place on an output
    /// `area` big; at the top-left when none is free.
    #[cfg(test)]
    pub fn add(&mut self, kind: Kind, area: (f32, f32)) {
        self.add_clear_of(kind, area, None);
    }

    /// As `Layout::add`, and not under `panel` (the gallery it is added
    /// from, wherever it stands) while there is room elsewhere.
    pub fn add_clear_of(&mut self, kind: Kind, area: (f32, f32), panel: Option<RectF>) {
        let size = kind.first_size();
        let place = self.free(size, area, panel).or_else(|| self.free(size, area, None));
        let (x, y) = place.unwrap_or((SIDE, TOP));
        self.widgets.push(Placed { kind, size, x, y });
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.widgets.len() {
            self.widgets.remove(i);
        }
    }

    /// Widget `i` at `size`: where it is if it fits there, else in the free
    /// place nearest to it (its own row first), else where it is.
    pub fn resize(&mut self, i: usize, size: Size, area: (f32, f32)) {
        let Some(w) = self.widgets.get(i).copied() else { return };
        let (x, y) = self.nearest(&w, size, area, i).unwrap_or((w.x, w.y));
        self.widgets[i] = Placed { size, x, y, ..w };
    }

    /// The free place for `w` (widget `i`) at `size` nearest to where it
    /// is: its corner kept, its right edge kept, or a cell of the grid or
    /// of its own row and column; a step down counts twice a step across.
    fn nearest(&self, w: &Placed, size: Size, area: (f32, f32), i: usize) -> Option<(f32, f32)> {
        let (nw, nh) = size.px();
        let (ow, _) = w.size.px();
        let cells = Cells::on(area);
        [(w.x, w.y), (w.x + ow - nw, w.y)]
            .into_iter()
            .chain(cells.corners(size))
            .filter(|&(x, y)| self.fits(RectF::new(x, y, nw, nh), area, Some(i)))
            .min_by(|a, b| nearer((w.x, w.y), *a, *b))
    }

    /// Where widget `i` dropped with its corner at `drop` lands: the free
    /// place on the desk's grid ([`Cells`]) nearest to the cell under it;
    /// `None` when no place on the grid is free for it.
    pub fn landing(&self, i: usize, drop: (f32, f32), area: (f32, f32)) -> Option<(f32, f32)> {
        let w = self.widgets.get(i)?;
        let cells = Cells::on(area);
        let under = cells.snap(w.size, drop);
        let (ww, wh) = w.size.px();
        cells.corners(w.size).filter(|&(x, y)| self.fits(RectF::new(x, y, ww, wh), area, Some(i))).min_by(|a, b| nearer(under, *a, *b))
    }

    /// Widget `i` dropped with its corner at `drop`: on its [`Layout::landing`],
    /// or back where it was taken from (`was`) when the grid has no room.
    pub fn put(&mut self, i: usize, drop: (f32, f32), area: (f32, f32), was: (f32, f32)) {
        let to = self.landing(i, drop, area).unwrap_or(was);
        if let Some(w) = self.widgets.get_mut(i) {
            (w.x, w.y) = to;
        }
    }

    /// Every widget onto the grid of an output `area` big: from the top
    /// left, each to the free cell nearest to where it stands (a layout
    /// from before the grid, or from an output of another size); one with
    /// no free cell stays where it is. Whether any moved.
    pub fn align(&mut self, area: (f32, f32)) -> bool {
        let cells = Cells::on(area);
        let mut order: Vec<usize> = (0..self.widgets.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (self.widgets[a], self.widgets[b]);
            a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
        });
        let mut placed: Vec<RectF> = Vec::new();
        let mut moved = false;
        for i in order {
            let w = self.widgets[i];
            let (ww, wh) = w.size.px();
            let free = |(x, y): (f32, f32)| {
                let r = RectF::new(x, y, ww, wh);
                r.x + r.w <= area.0 - SIDE + 0.5 && r.y + r.h <= area.1 - BOTTOM + 0.5 && placed.iter().all(|p| !overlaps(*p, r))
            };
            let to = cells.corners(w.size).filter(|c| free(*c)).min_by(|a, b| nearer((w.x, w.y), *a, *b)).unwrap_or((w.x, w.y));
            moved |= to != (w.x, w.y);
            (self.widgets[i].x, self.widgets[i].y) = to;
            placed.push(RectF::new(to.0, to.1, ww, wh));
        }
        moved
    }

    /// Whether `r` lies in the free part of the output and over no other widget (but `skip`).
    fn fits(&self, r: RectF, area: (f32, f32), skip: Option<usize>) -> bool {
        let inside = r.x >= SIDE && r.y >= TOP && r.x + r.w <= area.0 - SIDE && r.y + r.h <= area.1 - BOTTOM;
        inside && self.widgets.iter().enumerate().all(|(j, o)| Some(j) == skip || !overlaps(o.rect(), r))
    }

    /// The first free place for a widget of `size`, row by row on the grid,
    /// a gap clear of `panel`.
    fn free(&self, size: Size, area: (f32, f32), panel: Option<RectF>) -> Option<(f32, f32)> {
        let (w, h) = size.px();
        let clear = |r: RectF| panel.is_none_or(|p| !overlaps(RectF::new(p.x - GAP, p.y - GAP, p.w + 2.0 * GAP, p.h + 2.0 * GAP), r));
        Cells::on(area).corners(size).find(|&(x, y)| {
            let r = RectF::new(x, y, w, h);
            clear(r) && self.fits(r, area, None)
        })
    }
}

/// How place `a` compares with `b` as a new spot for a widget at `from`:
/// the less it moves, a step down or up counting twice a step aside (the
/// eye follows a row); at the same cost the shorter straight way, then the
/// higher, then the left one, so a tie never falls to the order tried.
fn nearer(from: (f32, f32), a: (f32, f32), b: (f32, f32)) -> std::cmp::Ordering {
    let cost = |(x, y): (f32, f32)| (x - from.0).abs() + 2.0 * (y - from.1).abs();
    let straight = |(x, y): (f32, f32)| (x - from.0).hypot(y - from.1);
    cost(a).total_cmp(&cost(b)).then(straight(a).total_cmp(&straight(b))).then(a.1.total_cmp(&b.1)).then(a.0.total_cmp(&b.0))
}

pub(super) fn overlaps(a: RectF, b: RectF) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[cfg(test)]
mod tests {
    use super::super::cells::STEP;
    use super::*;

    const AREA: (f32, f32) = (1920.0, 1080.0);

    /// The first column of the grid on [`AREA`].
    fn x0() -> f32 {
        Cells::on(AREA).x0
    }

    #[test]
    fn a_widget_added_from_the_gallery_lands_clear_of_it_wherever_it_stands() {
        // The gallery moved to the left: the first free place is right of it.
        let left = RectF::new(SIDE, TOP, 670.0, 800.0);
        let mut l = Layout::default();
        l.add_clear_of(Kind::Cpu, AREA, Some(left));
        let w = l.widgets[0].rect();
        assert!(w.x >= left.x + left.w + GAP && w.y == TOP, "{w:?}");
        // At the right: the top-left corner, as before.
        let right = RectF::new(AREA.0 - SIDE - 670.0, TOP, 670.0, 800.0);
        let mut l = Layout::default();
        l.add_clear_of(Kind::Cpu, AREA, Some(right));
        assert_eq!((l.widgets[0].x, l.widgets[0].y), (x0(), TOP));
        // No room clear of it: under it rather than nowhere.
        let all = RectF::new(0.0, 0.0, AREA.0, AREA.1);
        let mut l = Layout::default();
        l.add_clear_of(Kind::Cpu, AREA, Some(all));
        assert_eq!((l.widgets[0].x, l.widgets[0].y), (x0(), TOP));
    }

    #[test]
    fn of_two_places_that_cost_the_same_the_straighter_way_wins_whichever_is_tried_first() {
        use std::cmp::Ordering::{Greater, Less};
        // From the sandbox: «Ядра» grown to W had (424, 660) and (1600, 72) at the same cost.
        let from = (424.0, 72.0);
        let (down, far) = ((424.0, 660.0), (1600.0, 72.0));
        let cost = |p: (f32, f32)| (p.0 - from.0).abs() + 2.0 * (p.1 - from.1).abs();
        assert_eq!(cost(down), cost(far));
        assert_eq!(nearer(from, down, far), Less, "straight down, not to the far end");
        assert_eq!(nearer(from, far, down), Greater, "by the places, not their order");
        let mid = (700.0, 300.0);
        assert_eq!(nearer(mid, (700.0, 200.0), (700.0, 400.0)), Less, "as far up as down: the higher");
        assert_eq!(nearer(mid, (600.0, 300.0), (800.0, 300.0)), Less, "as far left as right: the left");
        assert_eq!(nearer(mid, mid, (708.0, 300.0)), Less, "staying beats moving");
    }

    #[test]
    fn new_widgets_take_the_first_free_place() {
        let mut l = Layout::default();
        l.add(Kind::Cpu, AREA);
        l.add(Kind::Gpu, AREA);
        l.add(Kind::Busiest, AREA);
        assert_eq!((l.widgets[0].x, l.widgets[0].y), (x0(), TOP));
        assert_eq!((l.widgets[1].x, l.widgets[1].y), (x0() + CELL + GAP, TOP));
        assert_eq!((l.widgets[2].x, l.widgets[2].y), (x0() + 2.0 * (CELL + GAP), TOP), "L goes beside them");
        let rects: Vec<RectF> = l.widgets.iter().map(Placed::rect).collect();
        assert!(!overlaps(rects[1], rects[2]));
    }

    #[test]
    fn a_widget_grows_in_place_or_moves_where_it_fits() {
        let mut l = Layout::default();
        l.add(Kind::Cpu, AREA);
        l.add(Kind::Gpu, AREA);
        l.resize(1, Size::M, AREA);
        assert_eq!((l.widgets[1].x, l.widgets[1].size), (x0() + CELL + GAP, Size::M), "room to its right");
        l.resize(0, Size::M, AREA);
        assert_ne!((l.widgets[0].x, l.widgets[0].y), (x0(), TOP), "the neighbour is in the way: it moves");
        assert!(!overlaps(l.widgets[0].rect(), l.widgets[1].rect()));
    }

    #[test]
    fn a_widget_that_grows_where_there_is_no_room_goes_to_the_nearest_free_place() {
        let mut l = Layout::default();
        for k in [Kind::Cpu, Kind::Cores, Kind::Gpu] {
            l.add(k, AREA);
        }
        // Cpu S, Cores M, Gpu S along the top row; Cores grows to four cells.
        let was = l.widgets[1];
        l.resize(1, Size::W, AREA);
        let w = l.widgets[1];
        assert_eq!((w.x, w.y), (was.x, TOP + CELL + GAP), "just under where it was, not at the far end of the row");
        for (a, b) in [(0, 1), (1, 2)] {
            assert!(!overlaps(l.widgets[a].rect(), l.widgets[b].rect()));
        }
        l.resize(1, Size::M, AREA);
        assert_eq!((l.widgets[1].x, l.widgets[1].y), (w.x, w.y), "smaller again: it stays");
    }

    #[test]
    fn a_drop_lands_on_the_nearest_free_cell_of_the_grid() {
        let g = Cells::on(AREA);
        let mut l = Layout::default();
        l.add(Kind::Cpu, AREA);
        l.add(Kind::Gpu, AREA);
        let was = (l.widgets[0].x, l.widgets[0].y);
        l.put(0, (g.x0 + 3.0 * STEP + 70.0, TOP + STEP - 60.0), AREA, was);
        assert_eq!((l.widgets[0].x, l.widgets[0].y), g.at(3, 1), "a little off a cell: on it");
        l.put(0, (5000.0, -50.0), AREA, was);
        assert_eq!((l.widgets[0].x, l.widgets[0].y), g.at(8, 0), "past the edge: the top-right corner");
        l.put(0, (l.widgets[1].x + 10.0, l.widgets[1].y), AREA, was);
        assert_eq!((l.widgets[0].x, l.widgets[0].y), g.at(0, 0), "onto another: the free cell nearest (its own old one)");
        assert!(!overlaps(l.widgets[0].rect(), l.widgets[1].rect()));
        // No room on the grid: back where it was taken from.
        let mut full = Layout::default();
        for _ in 0..g.cols * g.rows {
            full.widgets.push(Placed { kind: Kind::Cpu, size: Size::S, x: 0.0, y: 0.0 });
        }
        for (j, (x, y)) in g.corners(Size::S).enumerate() {
            (full.widgets[j].x, full.widgets[j].y) = (x, y);
        }
        full.widgets.push(Placed { kind: Kind::Gpu, size: Size::S, x: 3.0, y: 900.0 });
        let last = full.widgets.len() - 1;
        full.put(last, g.at(2, 2), AREA, (3.0, 900.0));
        assert_eq!((full.widgets[last].x, full.widgets[last].y), (3.0, 900.0));
    }

    #[test]
    fn a_layout_off_the_grid_is_put_on_it_nearest_first_without_overlaps() {
        let g = Cells::on(AREA);
        let mut l = Layout::default();
        // Placed by 8 px before the grid: a little off its cells.
        for (kind, size, x, y) in [(Kind::Cpu, Size::S, 32.0, 72.0), (Kind::Gpu, Size::S, 232.0, 80.0), (Kind::Pulse, Size::L, 1680.0, 72.0)] {
            l.widgets.push(Placed { kind, size, x, y });
        }
        assert!(l.align(AREA));
        let at = |i: usize| (l.widgets[i].x, l.widgets[i].y);
        assert_eq!(at(0), g.at(0, 0));
        assert_eq!(at(1), g.at(1, 0));
        assert_eq!(at(2), g.at(7, 0), "an L at the right edge: the top-right corner");
        assert!(!l.align(AREA), "on the grid: nothing moves");
        // Two on the same cell: the second goes to the nearest free one.
        let mut l = Layout::default();
        l.widgets.push(Placed { kind: Kind::Cpu, size: Size::S, x: 90.0, y: 72.0 });
        l.widgets.push(Placed { kind: Kind::Gpu, size: Size::S, x: 100.0, y: 80.0 });
        l.align(AREA);
        assert!(!overlaps(l.widgets[0].rect(), l.widgets[1].rect()));
    }

    #[test]
    fn every_kind_comes_in_its_first_size_and_the_bright_ones_are_the_new_eleven() {
        assert_eq!(Kind::ALL.iter().filter(|k| k.vivid()).count(), 11);
        assert!(!Kind::Journal.vivid() && Kind::Pulse.vivid() && Kind::Memmap.vivid());
        for k in Kind::ALL {
            assert_eq!(k.first_size(), k.sizes()[0], "{k:?}");
            let json = serde_json::to_string(&k).unwrap();
            assert_eq!(serde_json::from_str::<Kind>(&json).unwrap(), k);
        }
        let mut l = Layout::default();
        l.add(Kind::Week, AREA);
        assert_eq!(l.widgets[0].rect().w, 4.0 * CELL + 3.0 * GAP, "a week is wide");
    }

    #[test]
    fn the_saved_layout_reads_back_and_tolerates_old_files() {
        let mut l = Layout::default();
        l.add(Kind::Journal, AREA);
        let back: Layout = serde_json::from_str(&l.to_json()).unwrap();
        assert_eq!(back, l);
        assert_eq!(serde_json::from_str::<Layout>("{}").unwrap(), Layout::default());
    }
}
