// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Shell shortcuts as data: a default table (PC, and macOS mode on top of
//! it), overridden from the `shortcuts` section of `settings.json`.
//!
//! ```json
//! "shortcuts": {
//!   "terminal": "Super+Enter",
//!   "close": ["Alt+F4", "Super+Q"],
//!   "maximize": [],
//!   "desk": "Super+#",
//!   "mac": { "tile": "Cmd+T", "close": ["Cmd+Q", "Cmd+W @terminal"] }
//! }
//! ```
//!
//! An action lists its chords; they replace the action's defaults, `[]`
//! unbinds it. `#` stands for the digit keys 1…N, N being the number of
//! desktops (at most 9): only `desk` and `move_to_desk` take it.
//! ` @terminal` limits a chord to a focused terminal. Keys are physical
//! (evdev codes of the US layout), so Alt+T works in the Russian layout too.
//!
//! Matching: a chord fires while its modifiers are held; an extra Shift is
//! ignored (in macOS mode also an extra ⌥ or Ctrl) unless a chord naming it
//! is bound to the same key — the chord naming more modifiers wins. The
//! command bar's key and the Помощник's want their modifiers exactly:
//! Super+Space is the bar, Super+Shift+Space the Помощник, and Ctrl+Space
//! and Shift+Space belong to apps and input methods.
//!
//! Conflicts: entries from `settings.json` come before defaults, then the
//! order of [`Action::ALL`]; a chord already taken is ignored with a
//! warning. Console switching (Ctrl+Alt+F1…F12) and leaving NovaOS
//! (Ctrl+Alt+⌫) are fixed: nothing can take or remove them.

mod action;
mod chord;

pub use action::Action;
use action::*;
pub use chord::{parse_chord, Chord};
use chord::*;
use crate::input::Shortcut;
use nova_ipc::{ShortcutInfo, ShortcutTable};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

/// The `shortcuts` section of `settings.json`, kept as written so that a
/// hand-made mistake never costs the rest of the file.
pub type Config = BTreeMap<String, Value>;

/// Key of the macOS-mode table inside [`Config`].
const MAC: &str = "mac";

/// Digit keys reach desktops 1–9.
const MAX_DIGIT_DESKS: usize = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Mods(u8);

impl Mods {
    pub const NONE: Mods = Mods(0);
    pub const CTRL: Mods = Mods(1);
    pub const ALT: Mods = Mods(2);
    pub const SHIFT: Mods = Mods(4);
    /// Super, or ⌘ in macOS mode.
    pub const SUPER: Mods = Mods(8);

    pub fn new(ctrl: bool, alt: bool, shift: bool, sup: bool) -> Self {
        let bit = |on: bool, m: Mods| if on { m.0 } else { 0 };
        Mods(bit(ctrl, Self::CTRL) | bit(alt, Self::ALT) | bit(shift, Self::SHIFT) | bit(sup, Self::SUPER))
    }

    pub(crate) fn has(self, m: Mods) -> bool {
        self.0 & m.0 == m.0
    }

    pub(crate) fn with(self, m: Mods) -> Mods {
        Mods(self.0 | m.0)
    }

    pub(crate) fn without(self, m: Mods) -> Mods {
        Mods(self.0 & !m.0)
    }

    pub(crate) fn count(self) -> u32 {
        self.0.count_ones()
    }
}

/// Which table a chord belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Table {
    /// Always in effect.
    Pc,
    /// macOS mode: looked up first, ⌘ being the physical left ⌘ (Super).
    Mac,
}

impl Table {
    fn ignorable(self) -> Mods {
        match self {
            Table::Pc => Mods::SHIFT,
            // ⌘ chords never cared about the other modifiers (mackeys).
            Table::Mac => Mods::SHIFT.with(Mods::ALT).with(Mods::CTRL),
        }
    }

    fn super_name(self) -> &'static str {
        match self {
            Table::Pc => "Super",
            Table::Mac => "Cmd",
        }
    }
}

/// One table after defaults, overrides and conflicts.
#[derive(Debug, Default)]
struct Bindings {
    /// Every action's chords, in the order given.
    chords: BTreeMap<Action, Vec<Chord>>,
    /// Actions `settings.json` sets.
    custom: Vec<Action>,
    /// Key code → (modifiers, terminal only, shortcut, exact modifiers).
    keys: HashMap<u32, Vec<(Mods, bool, Shortcut, bool)>>,
}

/// The shortcuts in effect.
#[derive(Debug)]
pub struct Keymap {
    desks: usize,
    pc: Bindings,
    mac: Bindings,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap::build(&Config::new(), 1, false).0
    }
}

impl Keymap {
    /// The keymap for `config` and `desks` desktops, warning about entries
    /// that are ignored; `super_space_switches`: Super+Space switches the
    /// keyboard layout (Settings → Клавиатура), so the Помощник takes Alt+Space.
    pub fn new(config: &Config, desks: usize, super_space_switches: bool) -> Keymap {
        let (keymap, warnings) = Self::build(config, desks, super_space_switches);
        for w in warnings {
            tracing::warn!("settings.json shortcuts: {w}");
        }
        keymap
    }

    /// The keymap and a warning per ignored entry or chord.
    pub fn build(config: &Config, desks: usize, super_space_switches: bool) -> (Keymap, Vec<String>) {
        let mut warnings = Vec::new();
        if config.get(MAC).is_some_and(|v| !v.is_object()) {
            warnings.push("«mac» must be an object of actions, ignored".into());
        }
        let pc_config = entries(config, Table::Pc);
        let mac_config = entries(config, Table::Mac);
        let pc_defaults = [(Action::CommandBar, command_bar_chords(super_space_switches)), (Action::Assistant, assistant_chords(super_space_switches))].into_iter().chain(PC_DEFAULTS.iter().copied());
        let mac_defaults = [(Action::CommandBar, MAC_COMMAND_BAR), (Action::Assistant, MAC_ASSISTANT)].into_iter().chain(MAC_DEFAULTS.iter().copied());
        let pc = bindings(Table::Pc, pc_defaults, &pc_config, desks, &mut warnings);
        let mac = bindings(Table::Mac, mac_defaults, &mac_config, desks, &mut warnings);
        (Keymap { desks, pc, mac }, warnings)
    }

    fn table(&self, table: Table) -> &Bindings {
        match table {
            Table::Pc => &self.pc,
            Table::Mac => &self.mac,
        }
    }

    /// The shortcut for `code` pressed with `held`; `terminal`: a terminal
    /// has focus.
    pub fn lookup(&self, table: Table, code: u32, held: Mods, terminal: bool) -> Option<Shortcut> {
        if reserved(code, held) {
            return None;
        }
        let ignorable = table.ignorable();
        self.table(table)
            .keys
            .get(&code)?
            .iter()
            .filter(|(mods, term, _, exact)| {
                let extra = held.without(*mods);
                held.has(*mods) && (if *exact { extra == Mods::NONE } else { ignorable.has(extra) }) && (!term || terminal)
            })
            .max_by_key(|(mods, term, ..)| (mods.count(), *term))
            .map(|(_, _, s, _)| *s)
    }

    /// `1–3` for three desktops.
    fn desk_range(&self) -> String {
        match self.desks.min(MAX_DIGIT_DESKS) {
            0 | 1 => "1".into(),
            n => format!("1–{n}"),
        }
    }

    /// Settings → Сочетания: (label, keycaps) per row; `trigger` is the
    /// dictation key's caption.
    pub fn rows(&self, mac: bool, trigger: &str) -> Vec<(String, Vec<String>)> {
        let desks = self.desk_range();
        let (alt, rows) = if mac { ("⌥", MAC_ROWS) } else { ("Alt", PC_ROWS) };
        let mut out = Vec::new();
        for row in rows {
            match *row {
                Row::Vox => out.push((VOX_LABEL.to_owned(), vec![trigger.to_owned()])),
                Row::CopyPaste => out.push(("Копировать, вставить".to_owned(), vec!["⌘".into(), "C".into(), "V".into()])),
                Row::Console => out.push((CONSOLE_LABEL.to_owned(), vec!["Ctrl".into(), alt.into(), "F1–F12".into()])),
                Row::Quit => out.push((QUIT_LABEL.to_owned(), vec!["Ctrl".into(), alt.into(), "⌫".into()])),
                Row::Act(action, pc_fallback) => {
                    let own = |t: Table| self.table(t).chords.get(&action).cloned().unwrap_or_default();
                    let mut tables = Vec::new();
                    if mac {
                        tables.push(own(Table::Mac));
                    }
                    if !mac || pc_fallback {
                        tables.push(own(Table::Pc));
                    }
                    // Chords for any window first, terminal-only ones last.
                    let shown = tables
                        .iter()
                        .find_map(|cs| cs.iter().find(|c| !c.terminal))
                        .or_else(|| tables.iter().find_map(|cs| cs.first()));
                    if let Some(chord) = shown {
                        // A pin's `#` is 1–9 whatever the desktops.
                        let digits = if action == Action::Pin { format!("1–{}", crate::top_bar::pins::MAX) } else { desks.clone() };
                        out.push((action.label(&desks), chord.caps(mac, &digits)));
                    }
                }
            }
        }
        out
    }

    /// What Settings → Сочетания calls `action` (the command bar too).
    pub fn label(&self, action: Action) -> String {
        action.label(&self.desk_range())
    }

    /// The keycaps of `action`'s row in Settings → Сочетания, joined by
    /// spaces («Alt T»): what menus show beside it. Empty when unbound.
    pub fn caps(&self, action: Action, mac: bool) -> String {
        let label = action.label(&self.desk_range());
        self.rows(mac, "").into_iter().find(|(l, _)| *l == label).map(|(_, keys)| keys.join(" ")).unwrap_or_default()
    }

    /// Every shortcut for the control socket: the PC table with the fixed
    /// ones, then the macOS-mode table.
    pub fn list(&self) -> Vec<ShortcutInfo> {
        let desks = self.desk_range();
        let mut out = Vec::new();
        for (table, wire) in [(Table::Pc, ShortcutTable::Pc), (Table::Mac, ShortcutTable::Mac)] {
            let b = self.table(table);
            for action in Action::ALL {
                out.push(ShortcutInfo {
                    action: action.name().into(),
                    label: action.label(&desks),
                    table: wire,
                    chords: b.chords.get(&action).map(|cs| cs.iter().map(|c| c.text(table)).collect()).unwrap_or_default(),
                    fixed: false,
                    custom: b.custom.contains(&action),
                });
            }
            if table == Table::Pc {
                for (action, label, chord) in [(CONSOLE, CONSOLE_LABEL, "Ctrl+Alt+F1…F12"), (QUIT, QUIT_LABEL, "Ctrl+Alt+Backspace")] {
                    out.push(ShortcutInfo { action: action.into(), label: label.into(), table: wire, chords: vec![chord.into()], fixed: true, custom: false });
                }
            }
        }
        out
    }
}

/// Rows of Settings → Сочетания.
#[derive(Clone, Copy)]
enum Row {
    Vox,
    /// macOS mode: ⌘C / ⌘V reach apps as Ctrl+C / Ctrl+V.
    CopyPaste,
    /// An action; in macOS mode, `true` shows its PC chord when the macOS
    /// table has none.
    Act(Action, bool),
    Console,
    Quit,
}

/// An action without a chord has no row.
const PC_ROWS: &[Row] = &[
    Row::Vox,
    Row::Act(Action::CommandBar, true),
    Row::Act(Action::Assistant, true),
    Row::Act(Action::Terminal, true),
    Row::Act(Action::NewTab, true),
    Row::Act(Action::NextTab, true),
    Row::Act(Action::PrevTab, true),
    Row::Act(Action::Tile, true),
    Row::Act(Action::NextTiling, true),
    Row::Act(Action::GrowMaster, true),
    Row::Act(Action::ShrinkMaster, true),
    Row::Act(Action::MoreMasters, true),
    Row::Act(Action::FewerMasters, true),
    Row::Act(Action::SwapMaster, true),
    Row::Act(Action::Desk, true),
    Row::Act(Action::DeskLeft, true),
    Row::Act(Action::DeskRight, true),
    Row::Act(Action::MoveToDesk, true),
    Row::Act(Action::Maximize, true),
    Row::Act(Action::Minimize, true),
    Row::Act(Action::Fullscreen, true),
    Row::Act(Action::Close, true),
    Row::Act(Action::FocusNext, true),
    Row::Act(Action::OpenSettings, true),
    Row::Act(Action::ControlCentre, true),
    Row::Act(Action::NextLayout, true),
    Row::Act(Action::ToggleTheme, true),
    Row::Act(Action::Screenshot, true),
    Row::Act(Action::ScreenshotArea, true),
    Row::Act(Action::ScreenshotPanel, true),
    Row::Act(Action::Pin, true),
    Row::Act(Action::Game, false),
    Row::Console,
    Row::Quit,
];

/// macOS mode keeps to what a Mac user reaches for; Alt+M maximizes there
/// too but has no row unless the macOS table binds it.
const MAC_ROWS: &[Row] = &[
    Row::Vox,
    Row::Act(Action::CommandBar, true),
    Row::Act(Action::Assistant, true),
    Row::CopyPaste,
    Row::Act(Action::FocusNext, true),
    Row::Act(Action::Close, true),
    Row::Act(Action::Minimize, false),
    Row::Act(Action::Terminal, true),
    Row::Act(Action::NewTab, false),
    Row::Act(Action::NextTab, false),
    Row::Act(Action::PrevTab, false),
    Row::Act(Action::Desk, true),
    Row::Act(Action::DeskLeft, true),
    Row::Act(Action::DeskRight, true),
    Row::Act(Action::MoveToDesk, true),
    Row::Act(Action::Pin, true),
    Row::Act(Action::Fullscreen, true),
    Row::Act(Action::Tile, true),
    Row::Act(Action::NextTiling, true),
    Row::Act(Action::GrowMaster, true),
    Row::Act(Action::ShrinkMaster, true),
    Row::Act(Action::MoreMasters, true),
    Row::Act(Action::FewerMasters, true),
    Row::Act(Action::SwapMaster, true),
    Row::Act(Action::NextLayout, true),
    Row::Act(Action::OpenSettings, true),
    Row::Act(Action::ControlCentre, true),
    Row::Act(Action::ToggleTheme, true),
    Row::Act(Action::Screenshot, true),
    Row::Act(Action::ScreenshotArea, true),
    Row::Act(Action::ScreenshotPanel, true),
    Row::Act(Action::Game, false),
    Row::Act(Action::Maximize, false),
    Row::Quit,
];

/// Chords of one `settings.json` entry; `Err` when the entry is unusable
/// as a whole. Bad chords of a usable entry go to `bad`.
fn entry_chords(action: Action, value: &Value, bad: &mut Vec<String>) -> Result<Vec<Chord>, String> {
    let texts: Vec<&str> = match value {
        Value::Null => Vec::new(),
        Value::String(s) => vec![s],
        Value::Array(items) => items.iter().map(|v| v.as_str().ok_or("chords must be strings")).collect::<Result<_, _>>()?,
        _ => return Err("expected a chord, a list of chords or []".into()),
    };
    let mut chords = Vec::new();
    for text in &texts {
        match check_chord(action, text) {
            Ok(c) if !chords.contains(&c) => chords.push(c),
            Ok(_) => {}
            Err(e) => bad.push(e),
        }
    }
    if chords.is_empty() && !texts.is_empty() {
        return Err("no usable chord, defaults kept".into());
    }
    Ok(chords)
}

/// [`parse_chord`], and `#` only for the numbered actions.
fn check_chord(action: Action, text: &str) -> Result<Chord, String> {
    let chord = parse_chord(text)?;
    match (action.numbered(), chord.key == Key::Digits) {
        (true, false) => Err(format!("«{text}»: {} needs # for the desktop number", action.name())),
        (false, true) => Err(format!("«{text}»: only desk, move_to_desk and pin take #")),
        _ => Ok(chord),
    }
}

fn bindings<'a>(table: Table, defaults: impl Iterator<Item = (Action, &'a [&'a str])>, config: &Config, desks: usize, warnings: &mut Vec<String>) -> Bindings {
    let prefix = if table == Table::Mac { "mac." } else { "" };
    let mut b = Bindings::default();
    for (action, texts) in defaults {
        let chords = texts.iter().map(|t| parse_chord(t).expect("default shortcuts parse")).collect();
        b.chords.insert(action, chords);
    }
    for (name, value) in config {
        let Some(action) = Action::from_name(name) else {
            let why = if name == QUIT || name == CONSOLE { "fixed, cannot be changed" } else { "unknown action" };
            warnings.push(format!("{prefix}{name}: {why}, ignored"));
            continue;
        };
        let mut bad = Vec::new();
        let chords = entry_chords(action, value, &mut bad);
        warnings.extend(bad.into_iter().map(|e| format!("{prefix}{name}: {e}, ignored")));
        match chords {
            Ok(chords) => {
                b.chords.insert(action, chords);
                b.custom.push(action);
            }
            Err(e) => warnings.push(format!("{prefix}{name}: {e}")),
        }
    }
    // Custom entries claim their keys first, then the defaults.
    let order: Vec<Action> = Action::ALL
        .into_iter()
        .filter(|a| b.custom.contains(a))
        .chain(Action::ALL.into_iter().filter(|a| !b.custom.contains(a)))
        .collect();
    let mut owner: HashMap<(u32, Mods, bool), Action> = HashMap::new();
    for action in order {
        let custom = b.custom.contains(&action);
        let mut kept = Vec::new();
        for chord in b.chords.remove(&action).unwrap_or_default() {
            let mut any = false;
            for (code, desk) in chord.keys(action.digits(desks)) {
                match owner.get(&(code, chord.mods, chord.terminal)) {
                    Some(other) if *other != action => {
                        if custom {
                            warnings.push(format!("{prefix}{}: {} is taken by {}, ignored", action.name(), chord.text(table), other.name()));
                        }
                    }
                    _ => {
                        owner.insert((code, chord.mods, chord.terminal), action);
                        b.keys.entry(code).or_default().push((chord.mods, chord.terminal, action.shortcut(desk), action.exact()));
                        any = true;
                    }
                }
            }
            if any {
                kept.push(chord);
            }
        }
        b.chords.insert(action, kept);
    }
    b
}

/// Write `action`'s chords into `config` (`[]` unbinds it). Refused for
/// fixed or unknown actions, bad chords, and chords another entry of
/// `settings.json` already has; the defaults give way.
pub fn set(config: &mut Config, table: Table, action: &str, chords: &[String], desks: usize) -> Result<(), String> {
    let act = Action::from_name(action).ok_or_else(|| unknown(action))?;
    let parsed: Vec<Chord> = chords.iter().map(|t| check_chord(act, t)).collect::<Result<_, _>>()?;
    let mut entries = entries(config, table);
    let mine: Vec<(u32, Mods, bool)> = parsed.iter().flat_map(|c| c.keys(act.digits(desks)).into_iter().map(|(k, _)| (k, c.mods, c.terminal))).collect();
    for (name, value) in &entries {
        let Some(other) = Action::from_name(name).filter(|o| *o != act) else { continue };
        let theirs = entry_chords(other, value, &mut Vec::new()).unwrap_or_default();
        if let Some(c) = theirs.iter().find(|c| c.keys(other.digits(desks)).iter().any(|(k, _)| mine.contains(&(*k, c.mods, c.terminal)))) {
            return Err(format!("{} is already set for {name}", c.text(table)));
        }
    }
    let mut texts: Vec<Value> = parsed.iter().map(|c| Value::String(c.text(table))).collect();
    let value = if texts.len() == 1 { texts.remove(0) } else { Value::Array(texts) };
    entries.insert(action.to_owned(), value);
    store(config, table, entries);
    Ok(())
}

/// Back to the defaults: one action, or the whole table.
pub fn reset(config: &mut Config, table: Table, action: Option<&str>) -> Result<(), String> {
    let mut entries = entries(config, table);
    match action {
        Some(a) => {
            Action::from_name(a).ok_or_else(|| unknown(a))?;
            entries.remove(a);
        }
        None => entries.clear(),
    }
    store(config, table, entries);
    Ok(())
}

fn unknown(action: &str) -> String {
    if action == QUIT || action == CONSOLE {
        return format!("{action} is fixed");
    }
    let names: Vec<&str> = Action::ALL.iter().map(|a| a.name()).collect();
    format!("no action {action}: {}", names.join(", "))
}

/// One table's entries: the top level but `mac`, or what `mac` holds.
fn entries(config: &Config, table: Table) -> Config {
    match table {
        Table::Pc => config.iter().filter(|(k, _)| *k != MAC).map(|(k, v)| (k.clone(), v.clone())).collect(),
        Table::Mac => match config.get(MAC) {
            Some(Value::Object(map)) => map.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            _ => Config::new(),
        },
    }
}

/// Put one table's entries back; an empty `mac` goes away.
fn store(config: &mut Config, table: Table, entries: Config) {
    match table {
        Table::Pc => {
            config.retain(|k, _| k == MAC);
            config.extend(entries);
        }
        Table::Mac if entries.is_empty() => {
            config.remove(MAC);
        }
        Table::Mac => {
            config.insert(MAC.to_owned(), Value::Object(entries.into_iter().collect()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn config(v: Value) -> Config {
        v.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    const T: u32 = 20;
    const ENTER: u32 = 28;
    const Q: u32 = 16;
    const W: u32 = 17;
    const F: u32 = 33;
    const N: u32 = 49;

    fn m(ctrl: bool, alt: bool, shift: bool, sup: bool) -> Mods {
        Mods::new(ctrl, alt, shift, sup)
    }

    #[test]
    fn chords_parse_and_print() {
        let c = parse_chord("Ctrl+Alt+F2").unwrap_err();
        assert!(c.contains("fixed"), "{c}");
        assert!(parse_chord("ctrl + alt + backspace").unwrap_err().contains("fixed"));
        let c = parse_chord(" super+enter ").unwrap();
        assert_eq!((c.mods, c.key, c.terminal), (Mods::SUPER, Key::Code(ENTER), false));
        assert_eq!(c.text(Table::Pc), "Super+Enter");
        assert_eq!(c.text(Table::Mac), "Cmd+Enter");
        let c = parse_chord("⌘+W @terminal").unwrap();
        assert_eq!((c.mods, c.key, c.terminal), (Mods::SUPER, Key::Code(W), true));
        assert_eq!(c.text(Table::Mac), "Cmd+W @terminal");
        assert_eq!(parse_chord("Alt+Shift+#").unwrap().key, Key::Digits);
        assert_eq!(parse_chord("Cmd+Comma").unwrap(), parse_chord("Cmd+,").unwrap());
        assert_eq!(parse_chord("Alt+0").unwrap().key, Key::Code(11));
        assert_eq!(parse_chord("Alt+F12").unwrap().key, Key::Code(88));
        assert_eq!(parse_chord("Ctrl+Пробел").unwrap().key, Key::Code(57));
        assert_eq!(parse_chord("Print").unwrap().key, Key::Code(ev::PRINT), "Print types nothing: it may stand alone");
        for bad in ["T", "Shift+T", "Alt+", "Alt+Shift", "Alt+Foo", "Alt+T+Y", "Alt+F13", "", "Hyper+T"] {
            assert!(parse_chord(bad).is_err(), "{bad}");
        }
        assert!(parse_chord("Ctrl+Alt+F2").is_err() && parse_chord("Ctrl+Alt+Shift+Backspace").is_err(), "fixed chords");
        assert!(parse_chord("Alt+F2").is_ok() && parse_chord("Ctrl+Backspace").is_ok());
    }

    /// The matchers this table replaced, kept as they were.
    mod old {
        use super::*;
        use crate::input::TilingKey;
        /// `assistant_key`, checked before the other shortcuts.
        pub fn assistant(held: Mods, evdev: u32, mac: bool, super_space_switches: bool) -> Option<Shortcut> {
            if evdev != 57 || held.has(Mods::CTRL) {
                return None;
            }
            let (alt, logo) = (held.has(Mods::ALT), held.has(Mods::SUPER));
            let on = if mac || super_space_switches { alt && !logo } else { logo && !alt };
            // Since the command bar: Space opens it, Shift+Space the Помощник.
            on.then_some(if held.has(Mods::SHIFT) { Shortcut::OpenBrain } else { Shortcut::CommandBar })
        }
        /// Screenshots came later: ⇧Super+3/4/5, Print and ⇧Print.
        fn shot(held: Mods, evdev: u32) -> Option<Shortcut> {
            let shots = [Shortcut::ShotScreen, Shortcut::ShotArea, Shortcut::ShotPanel];
            match evdev {
                4..=6 if held == Mods::SHIFT.with(Mods::SUPER) => Some(shots[(evdev - 4) as usize]),
                // ⇧Super+2, the text of an area, came later still.
                3 if held == Mods::SHIFT.with(Mods::SUPER) => Some(Shortcut::ShotText),
                ev::PRINT if held == Mods::SHIFT => Some(Shortcut::ShotScreen),
                ev::PRINT if held == Mods::NONE => Some(Shortcut::ShotPanel),
                _ => None,
            }
        }
        pub fn pc(held: Mods, evdev: u32) -> Option<Shortcut> {
            if let Some(s) = shot(held, evdev) {
                return Some(s);
            }
            // Super+C, the control centre, came with it.
            if evdev == 46 && held.has(Mods::SUPER) && !held.has(Mods::ALT) && !held.has(Mods::CTRL) {
                return Some(Shortcut::ToggleControl);
            }
            // Super+H, minimizing, came with it.
            if evdev == 35 && held.has(Mods::SUPER) && !held.has(Mods::ALT) && !held.has(Mods::CTRL) {
                return Some(Shortcut::Minimize);
            }
            // Super+G, the game mode, came later still.
            if evdev == 34 && held.has(Mods::SUPER) && !held.has(Mods::ALT) && !held.has(Mods::CTRL) {
                return Some(Shortcut::Game);
            }
            if !held.has(Mods::ALT) || held.has(Mods::CTRL) || held.has(Mods::SUPER) {
                return None;
            }
            let shift = held.has(Mods::SHIFT);
            Some(match evdev {
                // The tiled layout's keys came later still.
                20 if shift => Shortcut::Tiling(TilingKey::Next),
                28 if shift => Shortcut::Tiling(TilingKey::SwapMaster),
                38 => Shortcut::Tiling(TilingKey::Grow),
                35 => Shortcut::Tiling(TilingKey::Shrink),
                23 => Shortcut::Tiling(TilingKey::MoreMasters),
                24 => Shortcut::Tiling(TilingKey::FewerMasters),
                20 => Shortcut::Tile,
                2..=4 if held.has(Mods::SHIFT) => Shortcut::MoveToDesk((evdev - 2) as usize),
                2..=4 => Shortcut::Desk((evdev - 2) as usize),
                28 => Shortcut::Terminal,
                62 => Shortcut::Close,
                50 => Shortcut::Maximize,
                15 => Shortcut::FocusNext,
                32 => Shortcut::ToggleTheme,
                _ => return None,
            })
        }
        /// `mac_key`: physical Ctrl and ⌘; `None` when the key went on unchanged
        /// or was re-sent to the app.
        pub fn mac(ctrl: bool, cmd: bool, shift: bool, evdev: u32, terminal: bool) -> Option<Shortcut> {
            if ctrl && !cmd {
                return (2..=4).contains(&evdev).then(|| Shortcut::Desk((evdev - 2) as usize));
            }
            if !cmd {
                return None;
            }
            match evdev {
                4..=6 if shift => Some([Shortcut::ShotScreen, Shortcut::ShotArea, Shortcut::ShotPanel][(evdev - 4) as usize]),
                3 if shift => Some(Shortcut::ShotText),
                15 => Some(Shortcut::FocusNext),
                16 => Some(Shortcut::Close),
                17 if terminal => Some(Shortcut::Close),
                49 if terminal => Some(Shortcut::Terminal),
                33 if ctrl => Some(Shortcut::Fullscreen),
                46 if ctrl => Some(Shortcut::ToggleControl),
                50 => Some(Shortcut::Minimize),
                34 if ctrl => Some(Shortcut::Game),
                51 => Some(Shortcut::OpenSettings),
                57 => Some(Shortcut::NextLayout),
                _ => None,
            }
        }
    }

    /// The desktop left or right: Ctrl+Win+arrows as in Windows, ⌃+arrows
    /// as on a Mac (where the PC chord works too).
    #[test]
    fn desk_steps_are_ctrl_arrows() {
        let k = Keymap::default_for(3);
        let both = Mods::CTRL.with(Mods::SUPER);
        assert_eq!(k.lookup(Table::Pc, 105, both, false), Some(Shortcut::DeskStep { right: false }));
        assert_eq!(k.lookup(Table::Pc, 106, both, false), Some(Shortcut::DeskStep { right: true }));
        assert_eq!(k.lookup(Table::Pc, 105, Mods::CTRL, false), None, "Ctrl+← jumps a word on a PC");
        assert_eq!(k.lookup(Table::Mac, 105, Mods::CTRL, true), Some(Shortcut::DeskStep { right: false }));
        assert_eq!(k.lookup(Table::Mac, 106, Mods::CTRL, false), Some(Shortcut::DeskStep { right: true }));
    }

    #[test]
    fn pins_are_super_and_ctrl_alt_digits() {
        let (k, _) = Keymap::build(&Config::new(), 3, false);
        assert_eq!(k.lookup(Table::Pc, 2, Mods::SUPER, false), Some(Shortcut::Pin(0)));
        assert_eq!(k.lookup(Table::Pc, 10, Mods::SUPER, false), Some(Shortcut::Pin(8)), "nine, whatever the desktops");
        assert_eq!(k.lookup(Table::Pc, 4, Mods::SUPER.with(Mods::SHIFT), false), Some(Shortcut::ShotScreen), "⇧Super+3 still shoots");
        assert_eq!(k.lookup(Table::Mac, 3, Mods::CTRL.with(Mods::ALT), false), Some(Shortcut::Pin(1)));
        assert_eq!(k.lookup(Table::Mac, 3, Mods::CTRL, false), Some(Shortcut::Desk(1)), "⌃2 is still the desktop");
    }

    #[test]
    fn the_lock_is_super_l_and_ctrl_cmd_q() {
        let (k, _) = Keymap::build(&Config::new(), 3, false);
        assert_eq!(k.lookup(Table::Pc, 38, Mods::SUPER, false), Some(Shortcut::Lock));
        assert_eq!(k.lookup(Table::Mac, 16, Mods::CTRL.with(Mods::SUPER), false), Some(Shortcut::Lock));
        assert_eq!(k.lookup(Table::Mac, 16, Mods::SUPER, false), Some(Shortcut::Close), "⌘Q still quits");
    }

    #[test]
    fn terminal_tabs_are_cmd_t_and_ctrl_tab() {
        let (k, _) = Keymap::build(&Config::new(), 3, false);
        let shift = |m: Mods| m.with(Mods::SHIFT);
        assert_eq!(k.lookup(Table::Mac, 20, Mods::SUPER, true), Some(Shortcut::NewTab));
        assert_eq!(k.lookup(Table::Mac, 20, Mods::SUPER, false), None, "⌘T is the app's own elsewhere");
        assert_eq!(k.lookup(Table::Mac, 27, shift(Mods::SUPER), true), Some(Shortcut::Tab { next: true }));
        assert_eq!(k.lookup(Table::Mac, 26, shift(Mods::SUPER), true), Some(Shortcut::Tab { next: false }));
        assert_eq!(k.lookup(Table::Pc, 20, shift(Mods::CTRL), true), Some(Shortcut::NewTab));
        assert_eq!(k.lookup(Table::Pc, 15, Mods::CTRL, true), Some(Shortcut::Tab { next: true }));
        assert_eq!(k.lookup(Table::Pc, 15, shift(Mods::CTRL), true), Some(Shortcut::Tab { next: false }), "the more modifiers, the closer the match");
        assert_eq!(k.lookup(Table::Pc, 15, Mods::CTRL, false), None);
    }

    /// Every key with every modifier set, PC and macOS mode, against the
    /// matchers this table replaced.
    #[test]
    fn defaults_are_the_old_bindings() {
        for super_space in [false, true] {
            let (k, warnings) = Keymap::build(&Config::new(), 3, super_space);
            assert!(warnings.is_empty(), "{warnings:?}");
            for bits in 0..16u8 {
                let held = Mods(bits);
                for code in 1..=127 {
                    // The desktop left or right came after the old matchers ([`desk_steps_are_ctrl_arrows`]).
                    if reserved(code, held) || (matches!(code, 105 | 106) && held.has(Mods::CTRL)) {
                        continue;
                    }
                    // So did the lock: Super+L, ⌃⌘Q ([`the_lock_is_super_l_and_ctrl_cmd_q`]).
                    if (code == 38 && held.has(Mods::SUPER)) || (code == 16 && held.has(Mods::CTRL) && held.has(Mods::SUPER)) {
                        continue;
                    }
                    // And the pins: Super+1…9, ⌃⌥1…9 ([`pins_are_super_and_ctrl_alt_digits`]).
                    if (2..=10).contains(&code) && (held.has(Mods::SUPER) || (held.has(Mods::CTRL) && held.has(Mods::ALT))) {
                        continue;
                    }
                    let old_pc = |mac| old::assistant(held, code, mac, super_space).or_else(|| old::pc(held, code));
                    assert_eq!(k.lookup(Table::Pc, code, held, false), old_pc(false), "PC {held:?} {code}");
                    for terminal in [false, true] {
                        // And a terminal's tabs: ⌘T, ⌘⇧[ ], Ctrl+Tab ([`terminal_tabs_are_cmd_t_and_ctrl_tab`]).
                        if terminal && matches!(code, 15 | 20 | 26 | 27) && (held.has(Mods::CTRL) || held.has(Mods::SUPER)) {
                            continue;
                        }
                        // macOS mode: the ⌘ table first; without ⌘ the key goes on to the PC one.
                        let (ctrl, cmd) = (held.has(Mods::CTRL), held.has(Mods::SUPER));
                        let new = k.lookup(Table::Mac, code, held, terminal).or_else(|| if cmd { None } else { k.lookup(Table::Pc, code, held, terminal) });
                        let old = old::mac(ctrl, cmd, held.has(Mods::SHIFT), code, terminal).or_else(|| if cmd { None } else { old_pc(true) });
                        assert_eq!(new, old, "Mac {held:?} {code} terminal {terminal} super_space {super_space}");
                    }
                }
            }
        }
    }

    #[test]
    fn default_rows_are_the_old_lists() {
        let k = Keymap::default_for(3);
        let pc: Vec<(String, Vec<String>)> = k.rows(false, "Правый ⌘");
        let expect: &[(&str, &[&str])] = &[
            (VOX_LABEL, &["Правый ⌘"]),
            ("Командная строка", &["Super", "Пробел"]),
            ("Помощник", &["Shift", "Super", "Пробел"]),
            ("Новый терминал", &["Alt", "Enter"]),
            ("Новая вкладка терминала", &["Ctrl", "Shift", "T"]),
            ("Следующая вкладка", &["Ctrl", "Tab"]),
            ("Предыдущая вкладка", &["Ctrl", "Shift", "Tab"]),
            ("Тайлинг колонками", &["Alt", "T"]),
            ("Следующая раскладка окон", &["Alt", "Shift", "T"]),
            ("Главное окно шире", &["Alt", "L"]),
            ("Главное окно уже", &["Alt", "H"]),
            ("Больше главных окон", &["Alt", "I"]),
            ("Меньше главных окон", &["Alt", "O"]),
            ("Окно на место главного", &["Alt", "Shift", "Enter"]),
            ("Рабочий стол 1–3", &["Alt", "1–3"]),
            ("Стол слева", &["Ctrl", "Super", "←"]),
            ("Стол справа", &["Ctrl", "Super", "→"]),
            ("Окно на стол 1–3", &["Alt", "Shift", "1–3"]),
            ("Развернуть окно", &["Alt", "M"]),
            ("Свернуть окно", &["Super", "H"]),
            ("Закрыть окно", &["Alt", "F4"]),
            ("Следующее окно", &["Alt", "Tab"]),
            ("Пункт управления", &["Super", "C"]),
            ("Сменить тему", &["Alt", "D"]),
            ("Снимок экрана", &["Shift", "Super", "3"]),
            ("Снимок области или окна", &["Shift", "Super", "4"]),
            ("Панель снимков", &["Shift", "Super", "5"]),
            ("Закреплённое окно 1–9", &["Super", "1–9"]),
            ("Игровой режим", &["Super", "G"]),
            ("Консоль 1–12", &["Ctrl", "Alt", "F1–F12"]),
            ("Выход из NovaOS", &["Ctrl", "Alt", "⌫"]),
        ];
        assert_eq!(pc, owned(expect));
        let mac = k.rows(true, "Правый ⌘");
        let expect: &[(&str, &[&str])] = &[
            (VOX_LABEL, &["Правый ⌘"]),
            ("Командная строка", &["⌥", "Пробел"]),
            ("Помощник", &["⌥", "Shift", "Пробел"]),
            ("Копировать, вставить", &["⌘", "C", "V"]),
            ("Следующее окно", &["⌘", "Tab"]),
            ("Закрыть окно", &["⌘", "Q"]),
            ("Свернуть окно", &["⌘", "M"]),
            ("Новый терминал", &["⌥", "Enter"]),
            ("Новая вкладка терминала", &["⌘", "T"]),
            ("Следующая вкладка", &["Shift", "⌘", "]"]),
            ("Предыдущая вкладка", &["Shift", "⌘", "["]),
            ("Рабочий стол 1–3", &["Ctrl", "1–3"]),
            ("Стол слева", &["Ctrl", "←"]),
            ("Стол справа", &["Ctrl", "→"]),
            ("Окно на стол 1–3", &["⌥", "Shift", "1–3"]),
            ("Закреплённое окно 1–9", &["Ctrl", "⌥", "1–9"]),
            ("Во весь экран", &["Ctrl", "⌘", "F"]),
            ("Тайлинг колонками", &["⌥", "T"]),
            ("Следующая раскладка окон", &["⌥", "Shift", "T"]),
            ("Главное окно шире", &["⌥", "L"]),
            ("Главное окно уже", &["⌥", "H"]),
            ("Больше главных окон", &["⌥", "I"]),
            ("Меньше главных окон", &["⌥", "O"]),
            ("Окно на место главного", &["⌥", "Shift", "Enter"]),
            ("Сменить язык", &["⌘", "Пробел"]),
            ("Настройки", &["⌘", ","]),
            ("Пункт управления", &["Ctrl", "⌘", "C"]),
            ("Сменить тему", &["⌥", "D"]),
            ("Снимок экрана", &["Shift", "⌘", "3"]),
            ("Снимок области или окна", &["Shift", "⌘", "4"]),
            ("Панель снимков", &["Shift", "⌘", "5"]),
            ("Игровой режим", &["Ctrl", "⌘", "G"]),
            ("Выход из NovaOS", &["Ctrl", "⌥", "⌫"]),
        ];
        assert_eq!(mac, owned(expect));
        // Super+Space switches the layout: the command bar takes Alt+Space.
        let k = Keymap::build(&Config::new(), 3, true).0;
        assert_eq!(k.rows(false, "")[1], ("Командная строка".to_string(), vec!["Alt".to_string(), "Пробел".to_string()]));
        assert_eq!(k.rows(true, "")[1], ("Командная строка".to_string(), vec!["⌥".to_string(), "Пробел".to_string()]));
    }

    #[test]
    fn menus_show_an_actions_keycaps() {
        let k = Keymap::build(&Config::new(), 3, true).0;
        assert_eq!(k.caps(Action::CommandBar, false), "Alt Пробел");
        assert_eq!(k.caps(Action::Assistant, true), "⌥ Shift Пробел");
        assert!(!k.caps(Action::Tile, false).is_empty());
    }

    fn owned(rows: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        rows.iter().map(|(l, ks)| (l.to_string(), ks.iter().map(|k| k.to_string()).collect())).collect()
    }

    impl Keymap {
        fn default_for(desks: usize) -> Keymap {
            Keymap::build(&Config::new(), desks, false).0
        }
    }

    #[test]
    fn desktops_follow_their_number() {
        let k = Keymap::default_for(5);
        assert_eq!(k.lookup(Table::Pc, 6, Mods::ALT, false), Some(Shortcut::Desk(4)));
        assert_eq!(k.lookup(Table::Pc, 6, Mods::ALT.with(Mods::SHIFT), false), Some(Shortcut::MoveToDesk(4)));
        assert_eq!(k.lookup(Table::Pc, 7, Mods::ALT, false), None);
        assert_eq!(k.lookup(Table::Mac, 6, Mods::CTRL, false), Some(Shortcut::Desk(4)));
        assert!(k.rows(false, "").iter().any(|(l, ks)| l == "Рабочий стол 1–5" && ks[1] == "1–5"));
        let k = Keymap::default_for(12);
        assert_eq!(k.lookup(Table::Pc, 10, Mods::ALT, false), Some(Shortcut::Desk(8)), "9 desktops on digit keys");
        assert_eq!(k.lookup(Table::Pc, 11, Mods::ALT, false), None);
        let k = Keymap::default_for(1);
        assert!(k.rows(false, "").iter().any(|(l, ks)| l == "Рабочий стол 1" && ks[1] == "1"));
    }

    #[test]
    fn overrides_replace_defaults() {
        let cfg = config(json!({
            "terminal": "Super+Enter",
            "close": ["Alt+F4", "Super+Q"],
            "maximize": [],
            "desk": "Super+#",
            "fullscreen": "Super+F",
            "mac": { "tile": "Cmd+T" }
        }));
        let (k, warnings) = Keymap::build(&cfg, 3, false);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(k.lookup(Table::Pc, ENTER, Mods::SUPER, false), Some(Shortcut::Terminal));
        assert_eq!(k.lookup(Table::Pc, ENTER, Mods::ALT, false), None, "the default is replaced");
        assert_eq!(k.lookup(Table::Pc, Q, Mods::SUPER, false), Some(Shortcut::Close));
        assert_eq!(k.lookup(Table::Pc, 62, Mods::ALT, false), Some(Shortcut::Close));
        assert_eq!(k.lookup(Table::Pc, 50, Mods::ALT, false), None, "unbound");
        assert_eq!(k.lookup(Table::Pc, 3, Mods::SUPER, false), Some(Shortcut::Desk(1)));
        assert_eq!(k.lookup(Table::Pc, 3, Mods::ALT, false), None);
        assert_eq!(k.lookup(Table::Pc, 3, Mods::ALT.with(Mods::SHIFT), false), Some(Shortcut::MoveToDesk(1)), "other actions keep defaults");
        assert_eq!(k.lookup(Table::Mac, T, Mods::SUPER, false), Some(Shortcut::Tile));
        assert_eq!(k.lookup(Table::Mac, Q, Mods::SUPER, false), Some(Shortcut::Close), "mac defaults stay");
        let rows = k.rows(false, "");
        assert!(rows.contains(&("Новый терминал".into(), vec!["Super".into(), "Enter".into()])), "{rows:?}");
        assert!(rows.contains(&("Во весь экран".into(), vec!["Super".into(), "F".into()])), "a new row for a bound action");
        assert!(!rows.iter().any(|(l, _)| l == "Развернуть окно"), "no row without a chord");
        let mac = k.rows(true, "");
        assert!(mac.contains(&("Тайлинг колонками".into(), vec!["⌘".into(), "T".into()])), "{mac:?}");
        let list = k.list();
        let close = list.iter().find(|s| s.action == "close" && s.table == ShortcutTable::Pc).unwrap();
        assert_eq!((close.chords.clone(), close.custom), (vec!["Alt+F4".to_string(), "Super+Q".to_string()], true));
        let quit = list.iter().find(|s| s.action == "quit").unwrap();
        assert!(quit.fixed);
    }

    #[test]
    fn bad_entries_are_ignored_with_a_warning() {
        let cfg = config(json!({
            "quit": "Alt+Q",
            "teleport": "Alt+P",
            "terminal": "Alt+Foo",
            "tile": ["Alt+Y", "Ctrl+Alt+Backspace", 3],
            "close": ["Super+W", "Ctrl+Alt+F3"],
            "desk": "Alt+D",
            "maximize": "Super+#",
            "mac": "yes"
        }));
        let (k, warnings) = Keymap::build(&cfg, 3, false);
        let has = |s: &str| warnings.iter().any(|w| w.contains(s));
        assert!(has("quit: fixed"), "{warnings:?}");
        assert!(has("teleport: unknown action"));
        assert!(has("terminal: no usable chord"));
        assert!(has("tile: chords must be strings"), "{warnings:?}");
        assert!(has("close: «Ctrl+Alt+F3» is fixed"));
        assert!(has("desk needs #"));
        assert!(has("only desk, move_to_desk and pin take #"));
        assert!(has("«mac» must be an object"));
        assert_eq!(k.lookup(Table::Pc, ENTER, Mods::ALT, false), Some(Shortcut::Terminal), "a useless entry keeps the default");
        assert_eq!(k.lookup(Table::Pc, T, Mods::ALT, false), Some(Shortcut::Tile), "a malformed entry keeps the default");
        assert_eq!(k.lookup(Table::Pc, W, Mods::SUPER, false), Some(Shortcut::Close), "good chords of an entry stay");
        assert_eq!(k.lookup(Table::Pc, 62, Mods::ALT, false), None);
        assert_eq!(k.lookup(Table::Pc, 2, Mods::ALT, false), Some(Shortcut::Desk(0)));
    }

    #[test]
    fn conflicts_resolve_predictably() {
        // A custom chord takes a default one away; between custom entries the
        // earlier action of Action::ALL wins.
        let cfg = config(json!({ "close": "Alt+T", "toggle_theme": "Alt+Enter", "terminal": "Alt+Enter", "maximize": "Alt+2" }));
        let (k, warnings) = Keymap::build(&cfg, 3, false);
        assert_eq!(k.lookup(Table::Pc, T, Mods::ALT, false), Some(Shortcut::Close), "custom beats the default Alt+T");
        assert_eq!(k.lookup(Table::Pc, ENTER, Mods::ALT, false), Some(Shortcut::Terminal), "terminal comes before toggle_theme");
        assert!(warnings.iter().any(|w| w.contains("toggle_theme: Alt+Enter is taken by terminal")), "{warnings:?}");
        assert_eq!(k.lookup(Table::Pc, 3, Mods::ALT, false), Some(Shortcut::Maximize), "one digit out of the desk family");
        assert_eq!(k.lookup(Table::Pc, 4, Mods::ALT, false), Some(Shortcut::Desk(2)));
        assert!(!k.rows(false, "").iter().any(|(l, _)| l == "Тайлинг колонками"), "tile lost its only chord");
        // The more specific chord wins; terminal-only chords win in terminals.
        let cfg = config(json!({ "tile": "Alt+Shift+T", "mac": { "terminal": "Cmd+T @terminal", "tile": "Cmd+T" } }));
        let (k, warnings) = Keymap::build(&cfg, 3, false);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(k.lookup(Table::Pc, T, Mods::ALT.with(Mods::SHIFT), false), Some(Shortcut::Tile));
        assert_eq!(k.lookup(Table::Pc, T, Mods::ALT, false), None);
        assert_eq!(k.lookup(Table::Mac, T, Mods::SUPER, true), Some(Shortcut::Terminal));
        assert_eq!(k.lookup(Table::Mac, T, Mods::SUPER, false), Some(Shortcut::Tile));
        assert_eq!(k.lookup(Table::Mac, N, Mods::SUPER, true), None, "the default ⌘N is replaced");
        // Fixed chords stay with the compositor even through lenient matching.
        let cfg = config(json!({ "mac": { "close": "Ctrl+F2" } }));
        let (k, _) = Keymap::build(&cfg, 3, false);
        assert_eq!(k.lookup(Table::Mac, 60, Mods::CTRL, false), Some(Shortcut::Close));
        assert_eq!(k.lookup(Table::Mac, 60, Mods::CTRL.with(Mods::ALT), false), None, "Ctrl+⌥+F2 switches consoles");
        assert_eq!(k.lookup(Table::Mac, F, m(true, false, false, true), false), Some(Shortcut::Fullscreen));
    }

    #[test]
    fn set_and_reset_edit_the_config() {
        let mut cfg = Config::new();
        set(&mut cfg, Table::Pc, "terminal", &["super+enter".into()], 3).unwrap();
        set(&mut cfg, Table::Mac, "close", &["Cmd+Q".into(), "Cmd+W @terminal".into()], 3).unwrap();
        set(&mut cfg, Table::Pc, "maximize", &[], 3).unwrap();
        assert_eq!(
            serde_json::to_value(&cfg).unwrap(),
            json!({ "terminal": "Super+Enter", "maximize": [], "mac": { "close": ["Cmd+Q", "Cmd+W @terminal"] } })
        );
        assert!(set(&mut cfg, Table::Pc, "tile", &["Super+Enter".into()], 3).unwrap_err().contains("already set for terminal"));
        assert!(set(&mut cfg, Table::Pc, "quit", &["Alt+Q".into()], 3).unwrap_err().contains("fixed"));
        assert!(set(&mut cfg, Table::Pc, "nope", &[], 3).unwrap_err().contains("no action nope"));
        assert!(set(&mut cfg, Table::Pc, "tile", &["Alt+Nope".into()], 3).is_err());
        set(&mut cfg, Table::Pc, "tile", &["Alt+T".into()], 3).unwrap();
        reset(&mut cfg, Table::Pc, Some("terminal")).unwrap();
        assert_eq!(serde_json::to_value(&cfg).unwrap(), json!({ "maximize": [], "tile": "Alt+T", "mac": { "close": ["Cmd+Q", "Cmd+W @terminal"] } }));
        reset(&mut cfg, Table::Pc, None).unwrap();
        assert_eq!(serde_json::to_value(&cfg).unwrap(), json!({ "mac": { "close": ["Cmd+Q", "Cmd+W @terminal"] } }));
        reset(&mut cfg, Table::Mac, None).unwrap();
        assert!(cfg.is_empty());
    }
}
