// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The buttons of apps that draw their own title bar (Telegram, Chrome,
//! GTK's header bars) as NovaOS's windows have them: minimise, maximise and
//! close on the right. Such apps take the set from the desktop's window
//! preferences (`org.gnome.desktop.wm.preferences button-layout`, through
//! GSettings or the settings portal), whose GNOME default `appmenu:close`
//! left Telegram with a close button only.

use super::{gtk::gsettings, Look, Toolkit};
use std::io;

/// NovaOS's controls, right of the title (`chrome/window.rs`).
const BUTTONS: &str = ":minimize,maximize,close";

/// The desktop's window preferences.
pub trait WmPreferences: Send + Sync {
    fn set_buttons(&self, layout: &str) -> io::Result<()>;
    /// Back to the desktop's default.
    fn reset_buttons(&self) -> io::Result<()>;
}

/// Through the `gsettings` program.
struct GSettings;

impl WmPreferences for GSettings {
    fn set_buttons(&self, layout: &str) -> io::Result<()> {
        gsettings(&["set", "org.gnome.desktop.wm.preferences", "button-layout", layout])
    }

    fn reset_buttons(&self) -> io::Result<()> {
        gsettings(&["reset", "org.gnome.desktop.wm.preferences", "button-layout"])
    }
}

pub struct WindowButtons {
    prefs: Box<dyn WmPreferences>,
}

impl WindowButtons {
    /// The session's desktop preferences.
    pub fn of_session() -> Self {
        Self { prefs: Box::new(GSettings) }
    }
}

impl Toolkit for WindowButtons {
    fn apply(&self, _: &Look) -> io::Result<()> {
        self.prefs.set_buttons(BUTTONS)
    }

    fn clear(&self) -> io::Result<()> {
        self.prefs.reset_buttons()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Default, Clone)]
    struct Heard(Arc<Mutex<Vec<String>>>);

    impl WmPreferences for Heard {
        fn set_buttons(&self, layout: &str) -> io::Result<()> {
            self.0.lock().unwrap().push(layout.to_string());
            Ok(())
        }
        fn reset_buttons(&self) -> io::Result<()> {
            self.0.lock().unwrap().push("reset".into());
            Ok(())
        }
    }

    #[test]
    fn apps_get_novaos_buttons_and_lose_them_with_the_switch() {
        let heard = Heard::default();
        let w = WindowButtons { prefs: Box::new(heard.clone()) };
        let theme = nova_theme::Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap();
        w.apply(&Look { theme, mode: nova_theme::Mode::Dark, accent: String::new() }).unwrap();
        w.clear().unwrap();
        assert_eq!(*heard.0.lock().unwrap(), [":minimize,maximize,close", "reset"]);
    }
}
