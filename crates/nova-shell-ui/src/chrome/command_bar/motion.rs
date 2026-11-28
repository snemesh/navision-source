// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The command bar in motion, after the kit's «Как работают анимации» and
//! «Замеры по кадрам»: the shape grows out of the top bar's centre pill on
//! the MORPH spring and goes back on EXIT; the search row, the selection's
//! plate and the rows come in a queue once the shape is there; a query that
//! changes the rows fades the ones that go in 100 ms, then brings new ones
//! in where they were, slides the ones that stay on STANDARD and lets the
//! height follow on STANDARD; the selection
//! moves on FOCUS; a launch makes the bar grow to 104 % as it fades in
//! 180 ms. Shapes move on springs ([`Role::PANEL_OPEN`],
//! [`Role::PANEL_CLOSE`], [`Role::GLIDE`], [`Role::SELECTION`]), opacity on
//! timed curves; a row or the plate moved again on its way, or a bar opened
//! again on its way out, goes on from where it is at the speed it has.
//! With less motion nothing grows or slides: the bar dissolves in and out
//! where it stands. Pure: the compositor steps it on the frame clock and
//! the bar draws its [`CommandPose`] over where it rests.

use super::*;
use nova_anim::{Animated, CubicBezier, Fade, Role, Tween};

/// The kit's curves: `OUT` brings things in, `IN` takes them away.
const OUT: CubicBezier = CubicBezier::ENTER;
const IN: CubicBezier = CubicBezier::LEAVE;
/// Open: the search row over 200 ms after 60, the selection's plate over
/// 200 after 120, each row over 220 after 110 + 30 per row, rising 8 px.
const FIELD: (f32, f32) = (0.06, 0.2);
const PLATE: (f32, f32) = (0.12, 0.2);
const ROWS_AFTER: f32 = 0.11;
const ROW_STEP: f32 = 0.03;
const ROW_IN: f32 = 0.22;
const RISE: f32 = 8.0;
/// A query: a row that goes fades in 100 ms, a new one comes in 160.
const GO: f32 = 0.1;
const COME: f32 = 0.16;
/// Close: the content in 90 ms, the panel in 120 from half the exit (150 ms).
const LEAVE: f32 = 0.09;
const FADE: f32 = 0.12;
const FADE_DELAY: f32 = 0.15;
/// Launch: to 104 % and transparent in 180 ms, ease-in.
const LAUNCH: f32 = 0.18;
const LAUNCH_GROW: f32 = 0.04;

/// `curve` over `secs` after `delay`, at `t` seconds: 0 → 1.
fn eased(t: f32, (delay, secs): (f32, f32), curve: CubicBezier) -> f32 {
    curve.at(((t - delay) / secs).clamp(0.0, 1.0))
}

/// How the bar ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// Open, or opening.
    Open,
    /// Back into the pill (Esc, a click outside).
    Close,
    /// A row ran: it grows and fades where it is.
    Launch,
}

/// One row on screen, by the key the compositor gave it.
#[derive(Debug, Clone)]
struct Row {
    key: u64,
    /// How far from its place it is drawn: it slides there.
    dy: Animated,
    /// It came after the opening's queue: its own fade, from when it came.
    came: Option<f32>,
}

/// A row that went: drawn where it was, fading out.
#[derive(Debug, Clone)]
struct Gone {
    row: CommandRow,
    at: usize,
    alpha: Tween,
}

/// The command bar's motion, stepped by the frame clock.
#[derive(Debug, Clone)]
pub struct CommandMotion {
    /// Where it grows from and goes back to.
    pill: RectF,
    /// From the pill (0) to its place (1): MORPH opening, EXIT closing.
    open: Animated,
    end: End,
    /// Seconds since it opened (its content's queue), and since it began to end.
    t: f32,
    ended: f32,
    /// The height it is coming from, and how far it got to the new one.
    from_h: Option<f32>,
    height: Animated,
    /// The selection's plate: its distance from its row, and that row.
    plate: Animated,
    selected: usize,
    rows: Vec<Row>,
    gone: Vec<Gone>,
    /// With less motion: the whole bar's opacity dissolving, in place of
    /// growing out of the pill and the content's queue.
    dissolve: Option<Tween>,
}

use super::super::control::Entrance;

/// The bar as it is drawn now.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandPose {
    pub pill: RectF,
    /// From the pill (0) to its place (1); past 1 while it overshoots.
    pub open: f32,
    /// The height it comes from and how far it got (0 → 1).
    pub height: Option<(f32, f32)>,
    /// The panel's opacity, and its content's on top of it.
    pub alpha: f32,
    pub content: f32,
    /// Its size against its own (a launch grows it).
    pub grow: f32,
    pub field: Entrance,
    /// The selection's plate: its offset from its row and its opacity.
    pub plate: Entrance,
    /// Each row of the view, in its order.
    pub rows: Vec<Entrance>,
    /// Rows that went: the row, its place then, how it is drawn.
    pub gone: Vec<(CommandRow, usize, f32)>,
    /// Ending: it takes no clicks.
    pub ending: bool,
}

impl CommandMotion {
    /// Opening out of `pill`, from `from` of the way (0: the pill itself;
    /// a bar on its way out turns back from where it is).
    pub fn opening(pill: RectF, from: f32) -> Self {
        Self::reopening(pill, Animated::new(from, Role::PANEL_OPEN.spring))
    }

    /// Opening out of `pill` from `way`, where a bar on its way out is
    /// and at the speed it has.
    pub fn reopening(pill: RectF, mut way: Animated) -> Self {
        Role::PANEL_OPEN.go(&mut way, 1.0, true);
        let height = Animated::new(1.0, Role::GLIDE.spring);
        let plate = Animated::new(0.0, Role::SELECTION.spring);
        Self { pill, open: way, end: End::Open, t: 0.0, ended: 0.0, from_h: None, height, plate, selected: 0, rows: Vec::new(), gone: Vec::new(), dissolve: None }
    }

    /// Open and at rest in its place, everything in.
    pub fn rest(pill: RectF) -> Self {
        Self { open: Animated::new(1.0, Role::PANEL_OPEN.spring), t: 10.0, ..Self::opening(pill, 1.0) }
    }

    /// At rest in its place, dissolving in (less motion).
    pub fn still(pill: RectF) -> Self {
        let mut alpha = Tween::new(0.0);
        Fade::DISSOLVE.run(&mut alpha, 1.0);
        Self { dissolve: Some(alpha), ..Self::rest(pill) }
    }

    /// How far out of the pill it is now, and how fast it goes.
    pub fn way(&self) -> Animated {
        self.open
    }

    /// Back into the pill without overshoot; dissolving where it stands with less motion.
    pub fn close(&mut self) {
        if self.end == End::Open {
            self.end = End::Close;
            self.ended = 0.0;
            match &mut self.dissolve {
                Some(alpha) => Fade::DISSOLVE.run(alpha, 0.0),
                None => Role::PANEL_CLOSE.go(&mut self.open, 0.0, true),
            }
        }
    }

    /// A row ran: it grows and fades where it is; it only dissolves with less motion.
    pub fn launch(&mut self) {
        if self.end == End::Open {
            self.end = End::Launch;
            self.ended = 0.0;
            if let Some(alpha) = &mut self.dissolve {
                Fade::DISSOLVE.run(alpha, 0.0);
            }
        }
    }

    /// It has ended and faded away: the compositor lets it go.
    pub fn finished(&self) -> bool {
        if let Some(alpha) = &self.dissolve {
            return self.end != End::Open && alpha.is_settled();
        }
        match self.end {
            End::Open => false,
            End::Close => self.ended >= FADE_DELAY + FADE && self.open.is_settled(),
            End::Launch => self.ended >= LAUNCH,
        }
    }

    /// The rows are now these (`keys` and their `rows`): the ones that stay
    /// slide from where they were, new ones come in, the rest fade where
    /// they were.
    pub fn rows(&mut self, keys: &[u64], old_rows: &[CommandRow]) {
        // The first rows of a bar dissolving in come with it.
        let queue = self.t < ROWS_AFTER + ROW_STEP * keys.len() as f32 + ROW_IN || self.dissolve.is_some();
        let entering = queue && self.end == End::Open && self.rows.is_empty();
        // New rows wait for the ones that go: no two titles in one place.
        let going = self.rows.iter().any(|r| !keys.contains(&r.key));
        let came = self.t + if going { GO } else { 0.0 };
        let mut next = Vec::with_capacity(keys.len());
        for (i, &key) in keys.iter().enumerate() {
            match self.rows.iter().position(|r| r.key == key) {
                Some(j) => {
                    let mut row = self.rows[j].clone();
                    row.dy.displace((j as f32 - i as f32) * cmd::ROW);
                    next.push(row);
                }
                // The first rows come in the opening's queue, later ones on their own.
                None => next.push(Row { key, dy: Animated::new(0.0, Role::GLIDE.spring), came: (!entering).then_some(came) }),
            }
        }
        for (j, old) in self.rows.iter().enumerate() {
            if !keys.contains(&old.key) {
                if let Some(row) = old_rows.get(j) {
                    let mut alpha = Tween::new(1.0);
                    alpha.set_target(0.0, GO, IN);
                    self.gone.push(Gone { row: row.clone(), at: j, alpha });
                }
            }
        }
        self.rows = next;
    }

    /// The selection is on row `i` now: its plate moves there.
    pub fn select(&mut self, i: usize) {
        if i != self.selected {
            self.plate.displace((self.selected as f32 - i as f32) * cmd::ROW);
            self.selected = i;
        }
    }

    /// Its content's height changes; it is `drawn` high now and follows on
    /// STANDARD. Not while it grows out of the pill: that carries it.
    pub fn resize(&mut self, drawn: f32) {
        if self.end == End::Open && (self.open.value() - 1.0).abs() < 0.02 {
            self.from_h = Some(drawn);
            self.height = Animated::new(0.0, Role::GLIDE.spring);
            self.height.set_target(1.0);
        }
    }

    /// Advance by `dt` seconds; `true` while anything moves.
    pub fn step(&mut self, dt: f32) -> bool {
        self.t += dt;
        if self.end != End::Open {
            self.ended += dt;
        }
        let mut moving = self.open.step(dt) | self.height.step(dt) | self.plate.step(dt);
        if let Some(alpha) = &mut self.dissolve {
            moving |= alpha.step(dt);
        }
        for row in &mut self.rows {
            moving |= row.dy.step(dt);
        }
        for gone in &mut self.gone {
            moving |= gone.alpha.step(dt);
        }
        self.gone.retain(|g| !g.alpha.is_settled());
        if self.height.is_settled() {
            self.from_h = None;
        }
        // The queues and fades are timed.
        moving |= match self.end {
            End::Open => self.t < ROWS_AFTER + ROW_STEP * cmd::ROWS as f32 + ROW_IN || self.rows.iter().any(|r| r.came.is_some_and(|c| self.t < c + COME)),
            End::Close => self.ended < FADE_DELAY + FADE,
            End::Launch => self.ended < LAUNCH,
        };
        moving
    }

    pub fn pose(&self) -> CommandPose {
        let t = self.t;
        let enter = |delay: f32, secs: f32| {
            let k = eased(t, (delay, secs), OUT);
            Entrance { alpha: k, dy: RISE * (1.0 - k), scale: 1.0 }
        };
        let e = self.ended;
        let (alpha, content, grow) = match (&self.dissolve, self.end) {
            (Some(fade), _) => (fade.value(), 1.0, 1.0),
            (None, End::Open) => (1.0, 1.0, 1.0),
            (None, End::Close) => (1.0 - eased(e, (FADE_DELAY, FADE), IN), 1.0 - eased(e, (0.0, LEAVE), IN), 1.0),
            (None, End::Launch) => {
                let k = eased(e, (0.0, LAUNCH), IN);
                (1.0 - k, 1.0, 1.0 + LAUNCH_GROW * k)
            }
        };
        let rows = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let e = match row.came {
                    None => enter(ROWS_AFTER + ROW_STEP * i as f32, ROW_IN),
                    Some(came) => {
                        let k = eased(t, (came, COME), OUT);
                        Entrance { alpha: k, dy: 0.0, scale: 1.0 }
                    }
                };
                Entrance { dy: e.dy + row.dy.value(), ..e }
            })
            .collect();
        let field = { let k = eased(t, FIELD, OUT); Entrance { alpha: k, dy: 0.0, scale: 1.0 } };
        let plate = Entrance { alpha: eased(t, PLATE, OUT), dy: self.plate.value(), scale: 1.0 };
        CommandPose {
            pill: self.pill,
            open: self.open.value(),
            height: self.from_h.map(|h| (h, self.height.value())),
            alpha,
            content,
            grow,
            field,
            plate,
            rows,
            gone: self.gone.iter().map(|g| (g.row.clone(), g.at, g.alpha.value())).collect(),
            ending: self.end != End::Open,
        }
    }
}

/// `a` to `b` by `k` (past 1 overshoots).
fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

impl CommandPose {
    /// The shape over its resting place `rest`: grown out of the pill as
    /// far as it is, its height on its way from the last one.
    pub fn shape(&self, rest: RectF) -> (RectF, f32) {
        let h = self.height.map_or(rest.h, |(from, k)| mix(from, rest.h, k));
        let k = self.open;
        let p = self.pill;
        let r = RectF::new(mix(p.x, rest.x, k), mix(p.y, rest.y, k), mix(p.w, rest.w, k), mix(p.h, h, k));
        (r, mix(p.h / 2.0, cmd::RADIUS, k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PILL: RectF = RectF { x: 660.0, y: 8.0, w: 280.0, h: 34.0 };
    const REST: RectF = RectF { x: 520.0, y: 92.0, w: 560.0, h: 381.0 };

    fn run(m: &mut CommandMotion, secs: f32) {
        let mut t = 0.0;
        while t < secs {
            m.step(1.0 / 120.0);
            t += 1.0 / 120.0;
        }
    }

    fn row(title: &str) -> CommandRow {
        CommandRow { title: title.into(), tag: String::new(), face: CommandFace::Glyph(Icon::Grid) }
    }

    #[test]
    fn it_grows_out_of_the_pill_then_its_content_comes_in_a_queue() {
        let mut m = CommandMotion::opening(PILL, 0.0);
        m.rows(&[1, 2, 3], &[]);
        let p = m.pose();
        assert_eq!(p.shape(REST), (PILL, 17.0), "it starts as the pill");
        assert!(p.field.alpha == 0.0 && p.rows[0].alpha == 0.0, "nothing inside yet");
        run(&mut m, 0.15);
        let p = m.pose();
        assert!(p.field.alpha > 0.0 && p.rows[2].alpha < p.rows[0].alpha, "the field first, the rows one by one");
        let mut peak: f32 = 0.0;
        for _ in 0..120 {
            m.step(1.0 / 120.0);
            peak = peak.max(m.pose().open);
        }
        assert!(peak > 1.0, "MORPH overshoots a little: {peak}");
        run(&mut m, 1.0);
        let p = m.pose();
        assert!((p.shape(REST).0.h - REST.h).abs() < 0.5 && p.rows.iter().all(|r| r.alpha == 1.0 && r.dy.abs() < 0.5));
        assert!(!m.step(1.0 / 120.0), "at rest nothing moves");
    }

    #[test]
    fn a_query_slides_the_rows_that_stay_and_fades_the_rest() {
        let mut m = CommandMotion::rest(PILL);
        let old = [row("a"), row("b"), row("c")];
        m.rows(&[1, 2, 3], &[]);
        m.rows(&[3], &old);
        let p = m.pose();
        assert_eq!(p.rows[0].dy, 2.0 * cmd::ROW, "«c» starts where it was, two rows down");
        assert_eq!(p.gone.len(), 2, "«a» and «b» fade where they were");
        m.resize(381.0);
        assert_eq!(m.pose().shape(RectF { h: 117.0, ..REST }).0.h, 381.0, "the height starts where it was drawn");
        run(&mut m, 0.15);
        assert!(m.pose().gone.is_empty(), "gone in 100 ms");
        run(&mut m, 1.0);
        let p = m.pose();
        assert!(p.rows[0].dy.abs() < 0.5 && (p.shape(RectF { h: 117.0, ..REST }).0.h - 117.0).abs() < 0.5);
        m.rows(&[3, 4], &[row("c")]);
        assert_eq!(m.pose().rows[1].alpha, 0.0, "a new row comes in on its own");
        run(&mut m, 0.2);
        assert_eq!(m.pose().rows[1].alpha, 1.0);
        m.rows(&[5], &[row("c"), row("d")]);
        run(&mut m, 0.09);
        assert_eq!(m.pose().rows[0].alpha, 0.0, "a new row waits while the old ones fade");
        run(&mut m, 0.3);
        assert_eq!(m.pose().rows[0].alpha, 1.0);
    }

    #[test]
    fn a_row_or_the_plate_moved_again_on_its_way_keeps_its_speed() {
        let mut m = CommandMotion::rest(PILL);
        m.rows(&[1, 2, 3], &[]);
        m.rows(&[3, 1, 2], &[row("a"), row("b"), row("c")]);
        run(&mut m, 0.05);
        let speed = m.rows[0].dy.velocity();
        assert!(speed != 0.0);
        m.rows(&[2, 3, 1], &[row("c"), row("a"), row("b")]);
        assert_eq!(m.rows[1].dy.velocity(), speed, "«c» goes on at its speed");
        m.select(2);
        run(&mut m, 0.03);
        let speed = m.plate.velocity();
        m.select(1);
        assert_eq!(m.plate.velocity(), speed);
    }

    #[test]
    fn opened_again_on_its_way_out_it_turns_back_at_the_speed_it_has() {
        let mut m = CommandMotion::opening(PILL, 0.0);
        run(&mut m, 0.5);
        m.close();
        run(&mut m, 0.06);
        let way = m.way();
        assert!(way.velocity() < 0.0);
        let again = CommandMotion::reopening(PILL, way);
        // Retargeted, where it is is kept to the last bit of an f32.
        assert!((again.way().value() - way.value()).abs() < 1e-6 && again.way().velocity() == way.velocity());
        assert_eq!(again.way().target(), 1.0);
    }

    #[test]
    fn with_less_motion_it_dissolves_in_and_out_where_it_stands() {
        let mut m = CommandMotion::still(PILL);
        m.rows(&[1], &[]);
        assert_eq!((m.pose().open, m.pose().alpha), (1.0, 0.0));
        run(&mut m, 0.06);
        assert!(m.pose().alpha > 0.0 && m.pose().alpha < 1.0 && m.pose().rows[0].alpha == 1.0);
        run(&mut m, 0.1);
        m.close();
        run(&mut m, 0.06);
        assert!(!m.finished() && m.pose().open == 1.0 && m.pose().alpha < 1.0);
        run(&mut m, 0.1);
        assert!(m.finished());
    }

    #[test]
    fn the_selection_s_plate_moves_on_focus() {
        let mut m = CommandMotion::rest(PILL);
        m.select(3);
        assert_eq!(m.pose().plate.dy, -3.0 * cmd::ROW, "it starts on the row it was on");
        run(&mut m, 0.5);
        assert!(m.pose().plate.dy.abs() < 0.5);
    }

    #[test]
    fn closing_goes_back_into_the_pill_and_a_launch_grows_and_fades() {
        let mut m = CommandMotion::rest(PILL);
        m.rows(&[1], &[]);
        run(&mut m, 0.3);
        m.close();
        assert_eq!((m.pose().content, m.pose().rows[0].alpha), (1.0, 1.0), "the content fades from where it was, not from its queue");
        run(&mut m, 0.1);
        let p = m.pose();
        assert!(p.content < 0.2 && p.alpha == 1.0 && p.ending, "the content goes first");
        run(&mut m, 1.0);
        assert!(m.finished() && m.pose().alpha == 0.0 && (m.pose().open).abs() < 0.01);
        let mut l = CommandMotion::rest(PILL);
        l.launch();
        run(&mut l, 0.1);
        let p = l.pose();
        assert!(p.grow > 1.0 && p.grow < 1.04 && p.alpha < 1.0 && p.alpha > 0.0);
        run(&mut l, 0.1);
        assert!(l.finished());
    }
}
