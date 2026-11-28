// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Monitors: listed, configured as Settings → Мониторы does, and virtual
//! ones plugged in and out (the headless backend's test hook).

use super::{Answer, Asker, Handler};
use crate::ipc::handle::{output_id, View};
use crate::outputs::control::Configure;
use crate::outputs::vrr::{VrrPolicy, VrrSetting};
use crate::state::NovaState;
use nova_ipc::{Message, Request};

/// A virtual monitor plugged in or out, or one given another size.
#[derive(Debug, PartialEq)]
pub enum Plug {
    /// `WxH` or `WxH@SCALE`.
    Add(String),
    Remove(String),
    /// Monitor `name` becomes `spec` (as [`Plug::Add`] takes it) in place, as
    /// a real one changes its mode: its windows stay on it.
    Resize { name: String, spec: String },
}

/// What monitor requests need of the compositor.
pub(crate) trait Monitors: View {
    /// Refused unless the backend has virtual monitors.
    fn plug(&mut self, plug: Plug) -> Result<(), String>;
    /// A monitor's mode, scale, variable refresh or turn changed (and kept).
    fn configure(&mut self, output: &str, change: Configure<'_>) -> Result<(), String>;
}

pub(crate) struct Outputs;

impl<S: Monitors> Handler<S> for Outputs {
    fn name(&self) -> &'static str {
        "outputs"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::Outputs | Request::AddOutput { .. } | Request::RemoveOutput { .. } | Request::ConfigureOutput { .. })
    }

    fn handle(&self, state: &mut S, _: Asker, req: Request) -> Answer {
        match req {
            Request::Outputs => Answer::Now(Message::Outputs { outputs: state.outputs() }),
            Request::AddOutput { mode } => match state.plug(Plug::Add(mode)) {
                Ok(()) => Answer::Now(Message::Outputs { outputs: state.outputs() }),
                Err(message) => Answer::error(message),
            },
            Request::RemoveOutput { output } => match output_id(state.desktop(), &output) {
                Ok(_) => Answer::done(state.plug(Plug::Remove(output))),
                Err(message) => Answer::error(message),
            },
            Request::ConfigureOutput { mode: None, scale: None, vrr: None, vrr_policy: None, transform: None, .. } => {
                Answer::error("nothing to change: give a mode, a scale, vrr or a transform")
            }
            Request::ConfigureOutput { output, mode, scale, vrr, vrr_policy, transform } => {
                let policy = match (vrr_policy.as_deref(), vrr) {
                    (Some(name), _) => match serde_json::from_value::<VrrPolicy>(serde_json::Value::String(name.to_owned())) {
                        Ok(p) => Some(p),
                        Err(_) => return Answer::error(format!("vrr is never, fullscreen or always, not {name}")),
                    },
                    (None, on) => on.map(|on| VrrSetting::Switch(on).policy()),
                };
                match output_id(state.desktop(), &output) {
                    Ok(_) => {
                        let change = Configure { mode: mode.as_deref(), scale, vrr: policy, transform: transform.as_deref() };
                        Answer::done(state.configure(&output, change))
                    }
                    Err(message) => Answer::error(message),
                }
            }
            _ => Answer::error("not a request about monitors"),
        }
    }
}

impl Monitors for NovaState {
    fn plug(&mut self, plug: Plug) -> Result<(), String> {
        let backend = self.backend.clone().ok_or("only the headless backend has virtual monitors")?;
        backend.plug(self, plug).inspect(|()| self.refresh_monitors())
    }

    fn configure(&mut self, output: &str, change: Configure<'_>) -> Result<(), String> {
        self.configure_output(output, change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::{handle::tests::with, Door};
    use nova_core::Rect;

    type Port = crate::ipc::handle::tests::With<Vec<Plug>>;

    impl Monitors for Port {
        fn plug(&mut self, plug: Plug) -> Result<(), String> {
            self.seen.push(plug);
            Ok(())
        }
        fn configure(&mut self, _: &str, _: Configure<'_>) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn monitors_are_named_before_they_change() {
        let mut port = with::<Vec<Plug>>();
        port.fake.desktop.add_output("HDMI-A-1", Rect::new(0.0, 0.0, 1920.0, 1080.0), Rect::new(12.0, 50.0, 1896.0, 934.0));
        let asker = Asker { id: 1, door: Door::Own };
        assert_eq!(Outputs.handle(&mut port, asker, Request::AddOutput { mode: "800x600".into() }), Answer::Now(Message::Outputs { outputs: Vec::new() }));
        assert!(matches!(Outputs.handle(&mut port, asker, Request::RemoveOutput { output: "VGA-9".into() }), Answer::Now(Message::Error { .. })));
        assert_eq!(Outputs.handle(&mut port, asker, Request::RemoveOutput { output: "HDMI-A-1".into() }), Answer::Now(Message::Ok));
        assert_eq!(port.seen, [Plug::Add("800x600".into()), Plug::Remove("HDMI-A-1".into())], "an unknown monitor is not unplugged");
        let nothing = Request::ConfigureOutput { output: "HDMI-A-1".into(), mode: None, scale: None, vrr: None, vrr_policy: None, transform: None };
        assert_eq!(Outputs.handle(&mut port, asker, nothing), Answer::error("nothing to change: give a mode, a scale, vrr or a transform"));
        let set = |vrr, vrr_policy: Option<&str>| {
            Request::ConfigureOutput { output: "HDMI-A-1".into(), mode: None, scale: None, vrr, vrr_policy: vrr_policy.map(Into::into), transform: None }
        };
        let turn = Request::ConfigureOutput { output: "HDMI-A-1".into(), mode: None, scale: None, vrr: None, vrr_policy: None, transform: Some("90".into()) };
        assert_eq!(Outputs.handle(&mut port, asker, turn), Answer::Now(Message::Ok), "a turn alone is a change");
        assert_eq!(Outputs.handle(&mut port, asker, set(None, Some("always"))), Answer::Now(Message::Ok));
        assert_eq!(Outputs.handle(&mut port, asker, set(Some(true), None)), Answer::Now(Message::Ok), "an older nova-ctl's switch still works");
        assert!(matches!(Outputs.handle(&mut port, asker, set(None, Some("sometimes"))), Answer::Now(Message::Error { .. })));
    }
}
