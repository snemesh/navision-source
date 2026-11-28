// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Time and looks: flashes fade, the thumbnail slides in and out, a
//! countdown counts; what each output's overlay shows now.

use crate::frame::clock::Redraw;
use super::*;
use nova_shell_ui::shot::{countdown_at, countdown_due, flash_alpha, flash_over, seconds_left};

impl NovaState {
    /// Runs after every dispatch: flashes fade, the thumbnail comes and
    /// goes, a countdown counts and takes.
    pub fn shot_tick(&mut self, now: Instant) {
        if self.lock.hides_desktop() && self.shot.picker.is_some() {
            self.shot_close();
        }
        let before = self.shot.flashes.len();
        self.shot.flashes.retain(|f| !flash_over(nova_anim::clock::between(f.start, now)));
        let mut redraw = !self.shot.flashes.is_empty() || before != self.shot.flashes.len();
        let heads: Vec<OutputId> = self.wm.heads().iter().map(|h| h.id).collect();
        let dragging = self.shot.dragging.is_some();
        if let Some(t) = &mut self.shot.thumb {
            if t.leaving.is_none() && !t.hover && !t.menu && !dragging && now >= t.until {
                t.leaving = Some(now);
            }
            let motion = t.motion(now);
            let gone = !heads.contains(&t.output) || motion.gone();
            redraw |= gone || motion.moving();
            if gone {
                self.shot.thumb = None;
            }
        }
        // What is under the pointer can change with no motion: the
        // thumbnail's buttons come with the hover they were drawn for
        // ([`Self::shot_next`] wakes for it).
        if self.shot.picker.is_some() || self.shot.thumb.is_some() {
            let hot = self.shot_hit(self.input.pointer_pos());
            if hot != self.shot.hot {
                self.shot.hot = hot;
                redraw = true;
            }
        }
        if let Some(c) = &mut self.shot.countdown {
            let elapsed = c.elapsed(now);
            if countdown_due(c.total, elapsed) {
                let (take, record) = (c.take, c.record);
                self.shot.countdown = None;
                if record {
                    self.screencast_start(take);
                } else {
                    self.shot_take(take, true, None, None, None);
                }
                redraw = true;
            } else if seconds_left(c.total, elapsed) != c.shown {
                c.shown = seconds_left(c.total, elapsed);
                redraw = true;
            }
        }
        if redraw {
            self.frame.redraw(Redraw::Shot);
        }
    }

    /// When the overlay next needs a look: `now` while it animates (the
    /// next frame), else the thumbnail's leaving or the countdown's next second.
    pub fn shot_next(&self, now: Instant) -> Option<Instant> {
        let mut at: Option<Instant> = None;
        let mut soon = |t: Instant| at = Some(at.map_or(t, |a| a.min(t)));
        if !self.shot.flashes.is_empty() {
            soon(now);
        }
        // The frame just drawn put another button under the resting pointer
        // (the thumbnail's buttons come with its hover): look once more.
        if (self.shot.picker.is_some() || self.shot.thumb.is_some()) && self.shot_hit(self.input.pointer_pos()) != self.shot.hot {
            soon(now);
        }
        if let Some(t) = &self.shot.thumb {
            if t.motion(now).moving() {
                soon(now);
            } else if !t.hover && !t.menu {
                soon(t.until);
            }
        }
        if let Some(c) = &self.shot.countdown {
            let left = c.until.saturating_duration_since(now);
            soon(now + Duration::from_nanos((left.as_nanos() % 1_000_000_000) as u64).max(Duration::from_millis(1))); // not motion: a timer
        }
        at
    }

    /// The free part of an output, in its own coordinates.
    pub(super) fn shot_zone(&self, output: OutputId) -> RectF {
        let s = self.wm.screen(output);
        let z = self.wm.head(output).map_or(s, |h| h.zone);
        RectF::new(z.x - s.x, z.y - s.y, z.w, z.h)
    }

    /// The overlay of `output` as it looks `now`, if anything of it is
    /// there; `name` is the output's name.
    pub fn shot_view<'a>(&'a self, output: OutputId, now: Instant, name: &'a str) -> Option<ShotView<'a>> {
        if self.lock.hides_desktop() {
            return None;
        }
        let s = self.wm.screen(output);
        let local = |r: Rect| RectF::new(r.x - s.x, r.y - s.y, r.w, r.h);
        let scale = self.wm.output_scale(output);
        let pos = self.input.pointer_pos();
        let picker = self.shot.picker.as_ref().map(|p| {
            let area = p.area.filter(|(o, _)| *o == output).map(|(_, r)| local(r));
            let area_px = area.map_or((0, 0), |a| ((a.w as f64 * scale).round() as i32, (a.h as f64 * scale).round() as i32));
            let window = p.window.filter(|id| self.wm.desktop().window(*id).is_some_and(|w| w.output == output)).and_then(|id| self.shot_window_pick(id, &local));
            PickerView {
                kind: p.kind,
                mode: p.mode,
                area,
                area_px,
                handles: p.kind == ShotKind::Panel && p.drag.is_none_or(|d| !matches!(d, Drag::New { started: true, .. })),
                window,
                here: self.wm.desktop().output_at(pos.x, pos.y) == Some(output),
                toolbar: p.output == output,
                cursor: self.settings.screenshots().cursor,
                timer: self.settings.screenshots().timer,
                output_name: name,
                hint: p.hint.as_deref(),
                hot: self.shot.hot.filter(|h| !h.on_thumb()),
                pressed: self.shot_pressed(),
                loupe: self.shot_loupe_view(output),
                text: p.text,
                record: p.record,
                sound: crate::screen::screencast::sound_of(&self.settings.screenshots().sound),
            }
        });
        let countdown = self.shot.countdown.as_ref().filter(|c| c.output == output).map(|c| {
            let target = match c.take {
                Take::Region(o, r) if o == output => Some((local(r), 0.0)),
                Take::Window { id, .. } => self.shot_window_pick(id, &local).map(|w| (w.rect, w.radius)),
                _ => None,
            };
            countdown_at(c.total, c.elapsed(now), target)
        });
        let flash = self.shot.flashes.iter().rev().find(|f| f.output == output);
        let flash = flash.map(|f| (local_rect(f.rect), flash_alpha(nova_anim::clock::between(f.start, now))));
        let thumb = match (&self.shot.thumb, &self.shot.dragging) {
            // Dragged: a smaller card under the pointer, on the output it is over.
            (Some(t), Some(_)) => (self.wm.desktop().output_at(pos.x, pos.y) == Some(output)).then(|| {
                let card = thumb_card(self.shot_zone(output), t.image);
                let (w, h) = (card.w * DRAG_SCALE, card.h * DRAG_SCALE);
                let (x, y) = (pos.x as f32 - s.x - w / 2.0, pos.y as f32 - s.y - h / 2.0);
                ThumbView { rect: RectF::new(x, y, w, h), hover: false, copied: t.copied, ghost: true, hot: None, menu: false }
            }),
            (Some(t), None) if t.output == output => {
                let rect = t.motion(now).rect(thumb_card(self.shot_zone(output), t.image));
                let hot = self.shot.hot.filter(|h| h.on_thumb());
                Some(ThumbView { rect, hover: t.hover, copied: t.copied, ghost: false, hot, menu: t.menu })
            }
            _ => None,
        };
        if picker.is_none() && countdown.is_none() && flash.is_none() && thumb.is_none() {
            return None;
        }
        Some(ShotView { picker, countdown, flash, thumb })
    }
}

/// Corners of a window that draws its own frame: NovaOS cannot know them,
/// and most such apps round theirs about this much.
const OWN_FRAME_RADIUS: f32 = 12.0;

impl NovaState {
    /// Window `id` as the picker shows it in `local` coordinates: its
    /// frame, its app's name (and its title where that says more) and the
    /// radius of its corners.
    pub(super) fn shot_window_pick(&self, id: WindowId, local: &dyn Fn(Rect) -> RectF) -> Option<WindowPick> {
        let p = self.wm.desktop().placements().into_iter().find(|p| p.id == id)?;
        let w = self.wm.desktop().window(id)?;
        let name = window_name(&nova_apps::app_name(&w.app_id), &w.app_id, &w.title);
        let radius = if p.framed { self.shell.theme().radius.outer } else { OWN_FRAME_RADIUS };
        Some(WindowPick { rect: local(p.frame), name, radius })
    }
}

/// A window's name in the picker: its app's human name, and its title where
/// that says more than the program's own name (foot calls itself «foot»).
fn window_name(app: &str, app_id: &str, title: &str) -> String {
    match title.trim() {
        "" => app.to_owned(),
        t if t == app || t.eq_ignore_ascii_case(app_id) => app.to_owned(),
        t if app.is_empty() => t.to_owned(),
        t => format!("{app} · {t}"),
    }
}

/// The dragged thumbnail's size against the card's.
const DRAG_SCALE: f32 = 0.6;

pub(super) fn local_rect(r: Rect) -> RectF {
    RectF::new(r.x, r.y, r.w, r.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_named_by_its_app_and_a_title_that_says_more() {
        assert_eq!(window_name("Терминал", "foot", "foot"), "Терминал");
        assert_eq!(window_name("Терминал", "foot", "~/projects — vim"), "Терминал · ~/projects — vim");
        assert_eq!(window_name("Файлы", "nova-files", "Файлы"), "Файлы");
        assert_eq!(window_name("Telegram", "org.telegram.desktop", ""), "Telegram");
        assert_eq!(window_name("", "", "Окно"), "Окно");
    }
}
