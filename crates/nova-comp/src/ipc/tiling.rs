// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `set_layout` on the control socket: the layout and numbers an agent
//! asks for, checked against what the shown desktop's layout reads before
//! anything changes.

use super::handle::Act;
use nova_core::{layout, Adjust, Command, Desktop};

/// What `set_layout` does on the shown desktop; an unknown layout or a
/// number the layout does not read is refused with what would do.
pub(super) fn set_layout(d: &Desktop, id: Option<String>, masters: Option<usize>, ratio: Option<f32>) -> Result<Vec<Act>, String> {
    if id.is_none() && masters.is_none() && ratio.is_none() {
        return Err("nothing to change: give a layout, masters or a ratio".into());
    }
    let chosen = match &id {
        Some(id) => layout::by_id(id).ok_or_else(|| format!("no layout {id:?}: there are {}", layout::ids().join(", ")))?,
        None => d.tiling().layout,
    };
    if let Some(r) = ratio.filter(|r| !(0.1..=0.9).contains(r)) {
        return Err(format!("ratio {r} is not between 0.1 and 0.9"));
    }
    let reads = chosen.reads();
    let mut acts = id.map(|id| vec![Act::Exec(Command::SetLayout(id))]).unwrap_or_default();
    for (adjust, what) in [(masters.map(Adjust::SetMasters), "masters"), (ratio.map(Adjust::SetRatio), "a ratio")] {
        let Some(adjust) = adjust else { continue };
        if !reads.takes(adjust) {
            return Err(format!("the {} layout has no {what}", chosen.id()));
        }
        acts.push(Act::Exec(Command::AdjustLayout(adjust)));
    }
    Ok(acts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::{LayoutConfig, Rect};

    fn desktop() -> Desktop {
        let a = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        Desktop::new(LayoutConfig { work_area: a, screen: a, gap: 10.0, min_size: (320.0, 200.0) }, 3)
    }

    fn commands(acts: Vec<Act>) -> Vec<Command> {
        acts.into_iter().filter_map(|a| if let Act::Exec(c) = a { Some(c) } else { None }).collect()
    }

    #[test]
    fn a_layout_and_its_numbers_become_commands() {
        let acts = set_layout(&desktop(), Some("master".into()), Some(2), Some(0.6)).unwrap();
        assert_eq!(
            commands(acts),
            [Command::SetLayout("master".into()), Command::AdjustLayout(Adjust::SetMasters(2)), Command::AdjustLayout(Adjust::SetRatio(0.6))]
        );
    }

    #[test]
    fn what_cannot_be_done_is_refused_with_what_can() {
        let d = desktop();
        assert!(set_layout(&d, Some("tabs".into()), None, None).unwrap_err().contains("columns, master"));
        assert!(set_layout(&d, None, Some(2), None).unwrap_err().contains("columns layout has no masters"));
        assert!(set_layout(&d, Some("dwindle".into()), Some(2), None).is_err(), "dwindle reads only the ratio");
        assert!(set_layout(&d, Some("dwindle".into()), None, Some(0.7)).is_ok());
        assert!(set_layout(&d, Some("master".into()), None, Some(1.5)).unwrap_err().contains("between"));
        assert!(set_layout(&d, None, None, None).is_err());
    }
}
