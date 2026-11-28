// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The w::app_name() window body (System Brain): sessions on the left, the
//! transcript of the shown session, and the message being typed. The
//! compositor draws the frame and title bar; this fills the window's
//! surface and returns what each region does when clicked.
//!
//! Nothing is clipped: like the Files lists, the transcript is laid out in
//! rows (lines of text, tool cards, approval cards: `rows`) and only rows
//! that fit the view whole are drawn. The rows are kept from frame to frame
//! (`layout`) and laid out again only for what changed.
//!
//! The «Профили» page (`profiles`, its fields `field`), the project
//! page (`project`) and «Задачи» (`tasks_page`) take the chat's place while they are open; the empty chat offers the choice of what a new
//! chat runs on (`choice`). Files given with a message are `attachments`.
//! «Разговор» (the composer's labelled button, the panel over it) is
//! `talk`; the sessions on the left — the dispatcher with its tasks under
//! it, then the chats by project — are `sidebar`. The layout is Claude
//! Code's: the title row (`title`) over the sidebar, the transcript and the
//! panes on the right (`panes`, a registry of [`panes::Pane`]s).
//! File edits show as diffs (`diff`), the agent's plan as a checklist
//! (`plan`). The header (`header`) names the chat; the chips under the
//! composer (`chips`) hold the folder, the «Автономно» switch, the model —
//! it opens the menu of models and autonomy (`menu`) — and the account's
//! limit (`limit`), with a tooltip (`tip`) once the pointer rests on one; the draft's
//! `/` and `@` list is `complete`. The agent's answers are Markdown, drawn by `md`
//! (styled text, lists, tables, highlighted code, SVG pictures).

mod attachments;
pub(crate) mod aside;
pub(crate) mod chat_menu;
pub(crate) mod tidy;
pub(crate) mod archive_work;
mod confirm;
pub(crate) mod autopilot;
pub(crate) mod erase;
pub(crate) mod forget;
pub(crate) mod edit_menu;
pub(crate) mod file_menu;
mod chips;
mod complete;
mod composer;
mod context;
mod diff;
mod empty;
mod field;
mod header;
pub(crate) mod keyed;
pub(crate) mod limit;
mod md;
pub(crate) mod kit;
mod menu;
pub(crate) use menu::chip_words;
mod gone;
pub(crate) mod user_desk;
pub(crate) mod note;
mod panes;
mod plan;
pub(crate) mod react;
mod page_head;
#[cfg(test)]
mod narrow_tests;
mod profiles;
pub(crate) mod reclaim_page;
pub(crate) mod board_page;
mod project;
pub mod queued;
pub(crate) mod read;
pub(crate) mod waiting;
pub(crate) mod asked;
mod read_only;
mod sign_in;
pub(crate) mod said;
pub(crate) mod shelf;
pub(crate) mod snooze;
mod sudo;
pub(crate) mod summary;
pub(crate) mod sidebar;
mod talk;
mod talk_capsule;
mod tasks_page;
pub(crate) mod cloud;
pub(crate) mod tip;
mod tiles;
mod title;
mod transcript;
mod wrap;

pub use field::FieldSpots;
pub(crate) use menu::{flyout_rows as menu_flyout_rows, rows as menu_rows, side_of as menu_side, Side as MenuSide};
pub(crate) use panes::{act as pane_act, name as pane_name, own as pane_own, Own as PaneOwn, offset as pane_offset, title as pane_title};
pub(crate) use panes::changes::ID as CHANGES;
pub(crate) use panes::terminal::{ID as TERMINAL, LINE as TERMINAL_LINE, SCREEN as TERMINAL_SCREEN};
pub use title::STRIP;
pub use md::Rich;
pub use talk::TalkAction;
pub use tasks_page::TasksAction;
pub use kit::KitAction;
pub(crate) use kit::name as kit_tab_name;
pub use project::ProjectAction;
pub use transcript::TranscriptRows;

use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_brain::profiles::{ApiKind, FormField};
use nova_brain::{Autonomy, BrainApp, Decision};
use nova_paint::{recipe, Button, Ids, PlateStyle, Press, TextStyle, Tint};
use nova_theme::{Color, Mode, Palette, Theme};
use crate::draft::DraftView;
use crate::select::{LineKey, Selection};
use crate::thumbs::{Thumb, Thumbs};
use composer::composer;
pub(crate) use sidebar::clock;
use sidebar::sidebar;
use transcript::transcript;

/// What a region of the window does.
#[derive(Debug, Clone, PartialEq)]
pub enum BrainAction {
    NewChat,
    Select(u64),
    /// A closed chat the search found: back from the archive, and shown.
    ShowArchived(u64),
    Close(u64),
    /// The shown chat's own question in words, over the composer ([`asked`]).
    Asked(asked::AskedAct),
    /// A waiting subtask's card over the composer ([`waiting`]).
    TaskCard(waiting::TaskAct),
    Answer(String, Decision),
    /// An option of a question the agent asks: its approval, the question,
    /// the option's label ([`nova_brain::question`]).
    Pick(String, usize, String),
    /// «Ответить» to a question with the options chosen.
    Reply(String),
    Interrupt,
    /// The composer's round stop button: [`Self::Interrupt`] too, a button
    /// of its own for its press.
    Stop,
    /// The shown dispatcher's button in the header: it rests (`true`: its
    /// tasks' news wait for someone to listen) or follows its tasks for the
    /// user who is away (`false`).
    Rest(bool),
    Send,
    /// A hint of the empty chat, by index into `BrainApp::hints`.
    Suggest(usize),
    /// Copy the text of the code block (or table) whose strip has this key.
    CopyCode(LineKey, String),
    /// A link in an answer: a web address, a file or folder.
    OpenLink(nova_brain::markdown::Link),
    /// A block's preview (HTML, a mermaid diagram, an SVG) in the browser.
    Preview(crate::open::Preview, String),
    /// The «Профили» page: open and close it, add, edit and delete a
    /// profile, the form's API, fields and buttons.
    Profiles,
    CloseProfiles,
    AddProfile,
    EditProfile(String),
    DeleteProfile(String),
    ProfileKind(ApiKind),
    ProfileField(FormField),
    SaveProfile,
    CancelProfile,
    /// «Проверить подключение» on the form; a saved server's «Проверить»;
    /// a model the server listed, into the form.
    CheckProfile,
    LookProfile(String),
    ServerModel(String),
    /// Settings → Помощник (the sidebar foot's gear, «Кто делает»'s last row).
    AssistantSettings,
    /// «Sudo без пароля» on the same page turned on (`true`) or off ([`sudo`]).
    Sudo(bool),
    /// «Разговор» and the «Голос помощника» page.
    Talk(TalkAction),
    /// «Войти» over the composer: the chat's CLI is signed out.
    SignIn(nova_brain::Provider),
    /// Take the draft's `i`-th file off (its chip's ×).
    Unattach(usize),
    /// «Прикрепить файлы» in the «+» menu: choose files to attach.
    Attach,
    /// Type this into the draft where the caret is: «+»'s `/` and `@`.
    Begin(&'static str),
    /// Show a diff whole, or fold it again (by tool call or approval id).
    Expand(String),
    /// Open the picture at this path (a thumbnail): «Разметка» or the viewer.
    Open(String),
    /// The model chip: open or close its menu; the open menu's own
    /// background (nothing), a press beside it (closes it), its choices.
    ModelMenu,
    /// Another chip with a menu: the permission mode, a new chat's folder.
    ChipMenu(nova_brain::models::Chip),
    Menu,
    CloseMenu,
    /// A menu's row that opens a flyout beside it («Усилие ›»): a press
    /// opens it (never closes it), as macOS's.
    Flyout(nova_brain::models::Flyout),
    PickModel(Option<String>),
    /// «Кто делает»: choice `0` of [`nova_brain::BrainApp::whos`].
    Who(nova_brain::who::AgentRef),
    /// The shown chat's own effort (`None`: Settings').
    PickEffort(Option<String>),
    PickAutonomy(Autonomy),
    /// «Обновить» in the limit chip's menu: every window read anew.
    RefreshLimits,
    /// «Сжать сейчас» in the context chip's menu: `/compact` to the CLI.
    Compact,
    /// «Выбрать папку…» in the folder menu: choose the folder a new chat
    /// runs in, or an open chat moves to.
    PickFolder,
    /// A recent folder in that menu: the new chat runs there, an open one moves there.
    PickRecent(String),
    /// «Пересоздать»: the shown chat's folder that went is made again ([`nova_brain::gone`]).
    RemakeFolder,
    /// «Забрать» on the card of the user's desktop lent to the shown task ([`user_desk`]).
    TakeDesk,
    /// A computer in that menu (`None`: this one): the new chat runs on it.
    PickHost(Option<String>),
    /// Take the `i`-th item of the draft's `/` or `@` list.
    Take(usize),
    /// The sidebar's search field: open the search (⌘K), or close it.
    Search,
    /// Back to the bottom of the transcript (its round button).
    ToBottom,
    /// Send the user's last message again (after a turn that failed).
    Retry,
    /// «Отменить»: the chat the limit stopped does not go on by itself.
    CancelResume,
    /// A line of text that does nothing, for screen readers and agents
    /// («Продолжу в 15:01», «Лимит сбросился, продолжаю · 13:21»).
    Said(String),
    /// The title row's sidebar button: show or hide the sessions.
    ToggleSidebar,
    /// A pane's button in the title row (or its ×): open or close it.
    TogglePane(nova_brain::layout::PaneId),
    /// A click a pane handles itself, with a word of its own ([`panes::Pane::act`]).
    Pane(nova_brain::layout::PaneId, String),
    /// The composer (focus) and the scrollable areas.
    Composer,
    Transcript,
    /// The agent's plan, a card in the transcript or pinned over it: its
    /// words are its own, not a row's under it; a press selects as in the
    /// transcript.
    Plan,
    /// A run's mark in the transcript («Запуск 7 · 22:00»): read as a label,
    /// a press selects as in the transcript.
    RunMark(String),
    Sidebar,
    /// Drag the sessions column’s right edge.
    ResizeSidebar,
    /// The sidebar: fold a group or the dispatcher's tasks, or open them.
    Fold(nova_brain::tree::Fold),
    /// «Задачи»: open the page of all the agents' work.
    Dispatcher,
    /// A press on that page ([`tasks_page`]).
    Tasks(TasksAction),
    /// «Отложить» a chat: its menu, a time, «Вернуть сейчас» ([`snooze`]).
    Snooze(snooze::SnoozeAct),
    /// «Настроить» and a press on its page ([`kit`]).
    Kit(KitAction),
    /// «Освободить место» and a press on its page ([`reclaim_page`]).
    Reclaim(reclaim_page::ReclaimAct),
    /// «Доска проекта» and a press on its page ([`board_page`]).
    Board(board_page::BoardAct),
    /// The CLIs' own sessions and worktrees ([`sidebar::history`]).
    History(sidebar::history::HistoryAction),
    /// The cloud sessions started here ([`cloud`]).
    Cloud(cloud::CloudAction),
    /// The project page and a project's menu in the sidebar.
    Project(ProjectAction),
    /// A group of the sidebar moved, hidden or shown ([`sidebar::arrange`]).
    Group(sidebar::arrange::GroupAction),
    /// The work beside the turn: a job stopped, files put back ([`nova_brain::work`]).
    Work(nova_brain::work::Act),
    /// A chat's menu and its name's field ([`chat_menu`]).
    Chat(chat_menu::ChatAct),
    /// «Освободить место», «Архивировать завершённые» ([`tidy`]).
    Tidy(tidy::TidyAct),
    /// The CLIs' sessions put away: a row's menu, a group's sweep ([`shelf`]).
    Shelf(shelf::ShelfAct),
    /// A file's menu in the transcript ([`file_menu`]).
    File(file_menu::FileAct),
    /// The menu of a right click on text ([`edit_menu`]).
    Edit(edit_menu::EditAct),
    /// «Удалить навсегда» and its card ([`erase`]).
    Erase(erase::EraseAct),
    /// A dispatcher's «Автопилот»: its header's button and its card ([`autopilot`]).
    Autopilot(autopilot::AutopilotAct),
    /// «Удалить проект…» of a project's menu and its card ([`forget`]).
    Forget(forget::ForgetAct),
    /// The card before archiving work ([`archive_work`]).
    ArchiveWork(archive_work::ArchiveAct),
    /// The side question's card ([`aside`]).
    Aside(aside::AsideAct),
    /// «Итог»: the header's button and its card ([`summary`]).
    Summary(summary::SummaryAct),
    /// The queue over the composer ([`queued`]).
    Queue(queued::QueueAct),
    /// The line over the composer: trouble, or what became of a chat ([`note`]).
    Note(note::NoteAct),
    /// The reaction bar's emoji `i` ([`nova_brain::react::SET`]) on the
    /// text selected in the transcript ([`react`]).
    React(usize),
    /// A line of a tool call's output under its card (its call and number,
    /// its text): a label of the whole line, the transcript's text to the pointer.
    Output(String, String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrainHit {
    pub rect: RectF,
    pub action: BrainAction,
    /// A button of Liquid Glass: it lights up while held and acts when
    /// let go over it ([`nova_app::press`]); the rest act on press.
    pub glass: bool,
}


mod g {
    /// Claude Code's sidebar and right column.
    pub const PANES: f32 = 480.0;
    /// The window is wide enough for the sidebar…
    pub const WITH_SIDEBAR: f32 = 680.0;
    /// …and for the panes beside the transcript.
    pub const WITH_PANES: f32 = 1100.0;
    pub const HEADER: f32 = 50.0;
    /// The transcript's margins (the mockup's `.scroll` and `.compose`).
    pub const PAD: f32 = 40.0;
    /// Reading width of the transcript, as Claude Code's.
    pub const MAX_TEXT: f32 = 720.0;
    pub const LINE: f32 = 21.0;
    pub const CODE_LINE: f32 = 19.0;
    pub const TOOL: f32 = 34.0;
    pub const DRAFT_LINE: f32 = 20.0;
    pub const DRAFT_LINES: usize = 6;
    /// The round send and stop button: glass of size M.
    pub const SEND: f32 = nova_paint::button::Size::M.height();
}

const VIOLET: (u32, u32) = (0xA890F2, 0x7255D8);

/// What the window adds to the model's picture: the text selected in the
/// transcript, the draft's lines as the pointer and the arrows use them, and
/// the code block just copied (its button says so a moment).
pub struct Marks<'a> {
    pub selection: &'a mut Selection,
    pub draft: &'a mut DraftView,
    pub copied: Option<LineKey>,
    /// The fields of the «Профили» form as drawn.
    pub form: &'a mut FieldSpots,
    /// The transcript's rows as last laid out.
    pub rows: &'a mut TranscriptRows,
    /// Files are dragged over the window: the chat shows where to drop.
    pub drop: bool,
    /// Glass buttons held down or springing back.
    pub pressed: &'a [(BrainAction, Press)],
    /// Thumbnails of attached pictures (none: glyphs only).
    pub thumbs: Option<&'a mut Thumbs>,
    /// What answers keep between frames (none: laid out every time, code
    /// plain, pictures as code).
    pub rich: Option<&'a mut Rich>,
    /// Where the pointer is over the window: a link under it is underlined.
    pub hover: Option<(f32, f32)>,
    /// «Разговор»'s microphone level as shown now, 0–1 (eased by the window).
    pub pulse: f32,
    /// The pointer has rested on this region long enough for its tooltip.
    pub tip: Option<&'a BrainAction>,
    /// The compositor's title strip the window took ([`STRIP`]): the title
    /// row is drawn there, clear of its controls. `None`: the compositor
    /// draws its own title bar and the row is a toolbar under it.
    pub strip: Option<nova_app::Strip>,
    /// The control Tab gave the keys to: a ring goes round it (`keyed`).
    pub keyed: Option<&'a BrainAction>,
    /// How the conversation reads ([`read`]).
    pub read: read::Read,
}

/// Whether the region doing `action` has a tooltip.
pub fn has_tip(action: &BrainAction) -> bool {
    matches!(
        action,
        BrainAction::PickAutonomy(_)
            | BrainAction::Talk(TalkAction::Toggle | TalkAction::MicOn)
            | BrainAction::Send
            | BrainAction::Stop
            | BrainAction::ChipMenu(nova_brain::models::Chip::Who | nova_brain::models::Chip::Context | nova_brain::models::Chip::Limit)
            | BrainAction::ModelMenu
            | BrainAction::Summary(summary::SummaryAct::Toggle)
    )
}

/// A laid-out body: what to draw, what regions do (bottom to top) and
/// where the composer is, for the input method.
pub struct Body {
    pub prims: Vec<Prim>,
    pub hits: Vec<BrainHit>,
    pub field: RectF,
    /// The parts besides the transcript the window's viewer may scroll.
    pub scrolled: Vec<Scrolled>,
    /// Lines of words that are no control but tell what is going on.
    pub said: Vec<said::Said>,
}

/// A part besides the transcript the window's viewer may scroll itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Sidebar,
    Pane(nova_brain::layout::PaneId),
}

/// A scrolled part as last laid out: the body's prims it was drawn as
/// (between its view's clip and its end), seen through `view`, scrolling
/// `max` at most — what the window tells its viewer (`Hint::Scroll`).
#[derive(Debug, Clone, Copy)]
pub struct Scrolled {
    pub part: Part,
    pub prims: (u32, u32),
    pub view: RectF,
    pub max: f32,
}

/// Lay out the window body, `size` logical px (the title bar is the
/// compositor's). `focused`: the window has the keyboard (the caret
/// shows).
/// The menus a press opens over any page: a project's, a chat's (from the
/// sidebar), a file's (from the transcript), «Отложить»'s times and «Своё время…».
fn menus(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    project::project_menu(b, app, body, m);
    chat_menu::chat_menu(b, app, body, m);
    file_menu::file_menu(b, app, body, m);
    edit_menu::edit_menu(b, app, body, m);
    tidy::tidy_menu(b, app, body, m);
    shelf::past_menu(b, app, body, m);
    snooze::menu(b, app, body, m);
    snooze::custom(b, app, body, m);
    erase::card(b, app, body, m);
    autopilot::card(b, app, body, m);
    forget::card(b, app, body, m);
    archive_work::card(b, app, body, m);
}

pub fn brain_body(app: &mut BrainApp, mut marks: Marks, size: (f32, f32), theme: &Theme, mode: Mode, focused: bool, m: &mut dyn Measure) -> Body {
    let mut out = Vec::new();
    let mut hits = Vec::new();
    let body = RectF::new(0.0, 0.0, size.0, size.1);
    let thumbs = marks.thumbs.take();
    let rich = marks.rich.take();
    let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(mode), theme, dark: mode == Mode::Dark, ids: nova_paint::Ids::new("b"), pressed: marks.pressed, thumbs, rich, hover: marks.hover, menu_hover: marks.hover, pulse: marks.pulse, clip: None, scrolled: Vec::new(), said: Vec::new(), read: marks.read };
    // A menu open over the page takes the pointer: no row under it is lit (#881).
    if app.projects.popup.is_some() || app.snoozing().is_some() || app.erasing().is_some() || app.menu.open {
        b.hover = None;
    }
    let side = app.layout.sidebar && body.w > g::WITH_SIDEBAR;
    let page = app.profiles.open || app.projects.open || app.tasks.open || app.kit_open() || app.reclaim().open || app.board().open;
    let left = if side { app.layout.sidebar_width(body.w) } else { 0.0 };
    let panes = !app.layout.panes().is_empty() && body.w - left > g::WITH_PANES - nova_brain::layout::SIDEBAR_WIDTH as f32 && !page;
    let right = if panes { panes::width(app, body.w - left, g::PANES) } else { 0.0 };
    let row = RectF::new(body.x, body.y, body.w, g::HEADER);
    let controls = marks.strip.map_or(0.0, |s| s.controls);
    let tools = title::row(&mut b, app, row, left, controls, m);
    let below = RectF::new(body.x, body.y + g::HEADER, body.w, body.h - g::HEADER);
    let main = RectF::new(below.x + left, below.y, below.w - left - right, below.h);
    if side {
        sidebar(&mut b, app, RectF::new(below.x, below.y, left, below.h), m);
    }
    if panes {
        panes::column(&mut b, app, RectF::new(main.x + main.w, below.y, right, below.h), m);
    }
    if app.board().open {
        marks.selection.lay_out(0, Vec::new(), m);
        board_page::page(&mut b, app, marks.form, main, focused, m);
        menus(&mut b, app, body, m);
        keyed_ring(&mut b, marks.keyed);
        let field = app.board().focus.and_then(|f| marks.form.rect(field::FieldKey::Board(f))).unwrap_or(main);
        let scrolled = std::mem::take(&mut b.scrolled);
        let said = std::mem::take(&mut b.said);
        return Body { prims: out, hits, field, scrolled, said };
    }
    if app.reclaim().open {
        marks.selection.lay_out(0, Vec::new(), m);
        reclaim_page::page(&mut b, app, main, m);
        menus(&mut b, app, body, m);
        let scrolled = std::mem::take(&mut b.scrolled);
        let said = std::mem::take(&mut b.said);
        return Body { prims: out, hits, field: main, scrolled, said };
    }
    if app.profiles.open {
        marks.selection.lay_out(0, Vec::new(), m);
        profiles::profiles(&mut b, app, marks.form, main, focused, m);
        menus(&mut b, app, body, m);
        let field = app.profiles.form.as_ref().and_then(|f| marks.form.rect(f.focus)).unwrap_or_default();
        let scrolled = std::mem::take(&mut b.scrolled);
        let said = std::mem::take(&mut b.said);
        return Body { prims: out, hits, field, scrolled, said };
    }
    if app.projects.open {
        marks.selection.lay_out(0, Vec::new(), m);
        project::page(&mut b, app, marks.form, main, body, focused, m);
        menus(&mut b, app, body, m);
        let form = app.projects.form.as_ref();
        let field = form.and_then(|f| marks.form.rect(f.focus)).unwrap_or(main);
        let scrolled = std::mem::take(&mut b.scrolled);
        let said = std::mem::take(&mut b.said);
        return Body { prims: out, hits, field, scrolled, said };
    }
    if app.kit_open() {
        marks.selection.lay_out(0, Vec::new(), m);
        marks.form.clear();
        kit::page(&mut b, app, marks.form, main, m);
        menus(&mut b, app, body, m);
        keyed_ring(&mut b, marks.keyed);
        let focused = app.projects.kit.form.focus().and_then(|f| marks.form.rect(field::FieldKey::Kit(f)));
        let scrolled = std::mem::take(&mut b.scrolled);
        let said = std::mem::take(&mut b.said);
        return Body { prims: out, hits, field: focused.unwrap_or(main), scrolled, said };
    }
    if app.tasks.open {
        marks.selection.lay_out(0, Vec::new(), m);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        tasks_page::page(&mut b, app, main, now, m);
        menus(&mut b, app, body, m);
        keyed_ring(&mut b, marks.keyed);
        let scrolled = std::mem::take(&mut b.scrolled);
        let said = std::mem::take(&mut b.said);
        return Body { prims: out, hits, field: main, scrolled, said };
    }
    // The header starts past the sessions' button even with them hidden.
    let head = left.max(title::CLEAR);
    header::header(&mut b, app, RectF::new(row.x + head, row.y, tools - row.x - head, g::HEADER), row.x + title::CLEAR, m);
    let placed = composer(&mut b, app, marks.draft, main, focused, m);
    let field = placed.field;
    let view = RectF::new(main.x, main.y, main.w, main.h - placed.height);
    if let Some(t) = app.cloud_shown().cloned() {
        marks.selection.lay_out(0, Vec::new(), m);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        cloud::page::page(&mut b, &t, view, now, m);
    } else if app.current.is_none() && app.transcript.is_empty() && !app.starting {
        // Nothing to select: a press there has no text to land on.
        marks.selection.lay_out(0, Vec::new(), m);
        empty::empty(&mut b, app, view, m);
    } else {
        transcript(&mut b, app, view, &mut marks, m);
        summary::card(&mut b, app, view, m);
    }
    if marks.drop {
        attachments::drop_target(&mut b, RectF::new(main.x + 12.0, main.y + 12.0, main.w - 24.0, main.h - 24.0), m);
    }
    if let Some(popup) = app.popup() {
        complete::popup(&mut b, &popup, placed.rect.x, (body.y + 8.0, placed.rect.y - 8.0), placed.rect.w, m);
    }
    menus(&mut b, app, body, m);
    if app.menu.open {
        menu::menu(&mut b, app, &placed, body, m);
    } else {
        keyed_ring(&mut b, marks.keyed);
        let header_tip = |a: &BrainAction| summary::tip(&b.hits[..], a);
        if let Some((at, text)) = marks.tip.and_then(|a| tip::composer_tip(app, a, &placed).or_else(|| header_tip(a))) {
            tip::tip(&mut b, at, &text, body, m);
        }
    }
    let scrolled = std::mem::take(&mut b.scrolled);
    let said = std::mem::take(&mut b.said);
    Body { prims: out, hits, field, scrolled, said }
}

/// The ring round the control that has the keys, where it was just drawn.
fn keyed_ring(b: &mut B, keyed: Option<&BrainAction>) {
    if let Some(r) = keyed.and_then(|a| b.hits.iter().rev().find(|h| h.action == *a)).map(|h| h.rect) {
        keyed::ring(b, r);
    }
}

/// Drawing context.
struct B<'a> {
    out: &'a mut Vec<Prim>,
    hits: &'a mut Vec<BrainHit>,
    p: &'a Palette,
    theme: &'a Theme,
    dark: bool,
    /// Names the plates and shadows the same from frame to frame.
    ids: Ids,
    pressed: &'a [(BrainAction, Press)],
    thumbs: Option<&'a mut Thumbs>,
    rich: Option<&'a mut Rich>,
    hover: Option<(f32, f32)>,
    /// The pointer for the rows of an open menu: `hover` is off then, so
    /// nothing under the menu lights (#887).
    menu_hover: Option<(f32, f32)>,
    /// «Разговор»'s microphone level as shown, 0–1.
    pulse: f32,
    /// The scrolled view being drawn ([`B::clip`]): what is drawn is cut
    /// to it, and so are the hits.
    clip: Option<RectF>,
    /// The parts besides the transcript the window's viewer may scroll.
    scrolled: Vec<Scrolled>,
    /// The lines a screen reader is told ([`said`]).
    said: Vec<said::Said>,
    /// How the conversation reads ([`read`]).
    read: read::Read,
}

// What every app's context draws with: the names, plates, text and icons.
nova_paint::draw_kit!(B<'_>: core, text, buttons, lit);

impl B<'_> {
    /// How far down `draw` reaches, drawn aside with this frame's look: what
    /// it draws, its hits and ids are not this frame's. For a page that
    /// scrolls, whose height is what it draws (`profiles`, #1696).
    fn reach(&self, draw: impl for<'b> FnOnce(&mut B<'b>) -> f32) -> f32 {
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        let mut aside = B {
            out: &mut out, hits: &mut hits, p: self.p, theme: self.theme, dark: self.dark, ids: Ids::new("aside"), pressed: &[], thumbs: None,
            rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: self.read,
        };
        draw(&mut aside)
    }
    /// The thumbnail of the picture at `path` for a square of `side` px.
    fn thumb(&mut self, path: &std::path::Path, side: f32) -> Thumb {
        self.thumbs.as_deref_mut().map_or(Thumb::Failed, |t| t.get(path, side))
    }
    /// The picture at `path` as a tile `side` px wide, corners `radius` round.
    fn tile(&mut self, path: &std::path::Path, side: f32, radius: f32) -> Thumb {
        self.thumbs.as_deref_mut().map_or(Thumb::Failed, |t| t.tile(path, side, radius))
    }
    /// Pixels per logical px, as the thumbnails are made.
    fn scale(&self) -> f32 {
        self.thumbs.as_deref().map_or(1.0, |t| t.scale() as f32)
    }
    fn hit(&mut self, rect: RectF, action: BrainAction) {
        let Some(rect) = self.clipped(rect) else { return };
        self.hits.push(BrainHit { rect, action, glass: false });
    }
    /// What of `rect` takes clicks inside the scrolled view being drawn.
    /// The pointer is over the part of `rect` its view shows (not under an
    /// open menu: `hover` is off then).
    fn hovered(&self, rect: RectF) -> bool {
        self.hover.is_some_and(|at| self.clipped(rect).is_some_and(|seen| seen.contains(at)))
    }
    fn clipped(&self, rect: RectF) -> Option<RectF> {
        self.clip.map_or(Some(rect), |view| nova_app::within(rect, view))
    }
    /// The part `part` was drawn as the prims from `from` on, up to now.
    fn scrolled(&mut self, part: Part, from: usize, view: RectF, max: f32) {
        self.scrolled.push(Scrolled { part, prims: (from as u32, self.out.len() as u32), view, max });
    }
    /// What comes next is a scrolled view's, cut to `view` (rows halfway
    /// out of it, a list pulled past its edge); `None`: the view ends.
    fn clip(&mut self, view: Option<RectF>) {
        self.clip = view;
        self.out.push(Prim::Clip(view));
    }
    /// How the glass button doing `action` is pressed.
    fn press(&self, action: &BrainAction) -> Press {
        self.pressed.iter().find(|(a, _)| a == action).map_or(Press::REST, |(_, p)| *p)
    }
    fn drops(&mut self, tag: &str, rect: RectF, radius: f32, drops: &[(f32, f32, f32, Color)]) {
        let id = self.id(tag);
        self.out.extend(recipe::shadows(&id, rect, radius, drops));
    }
    fn mono(&self, size: f32, color: Color) -> TextStyle {
        TextStyle { size, weight: 400, color, mono: true, read: 0, tracking: 0.0, italic: false }
    }
    fn text1(&self) -> Color {
        self.p.text
    }
    fn text2(&self) -> Color {
        self.p.text_secondary
    }
    fn strong(&self, r: f32) -> PlateStyle {
        recipe::strong(self.p, r)
    }
    /// Raised chip: tile-strong + `0 1px 0 edge, 0 6px 14px -8px ws2`.
    fn raised(&mut self, tag: &str, rect: RectF, r: f32) {
        let drops = recipe::chip_drops(self.p);
        self.drops(tag, rect, r, &drops);
        let s = self.strong(r);
        self.plate(tag, rect, s);
    }
    /// Selected row (`--selfrost`).
    fn selfrost(&mut self, tag: &str, rect: RectF, r: f32) {
        let edge = self.p.edge;
        self.drops(tag, rect, r, &[(1.0, 0.0, 0.0, edge)]);
        let (a, z) = if self.dark { (0.15, 0.07) } else { (0.5, 0.28) };
        let style = PlateStyle { rim: Color::WHITE.with_alpha(0.5), ring: self.p.hair_soft, ..PlateStyle::fill(r, Color::WHITE.with_alpha(a), Color::WHITE.with_alpha(z)) };
        self.plate(tag, rect, style);
    }
    /// Frosted panel (`--frost`).
    fn frost(&mut self, tag: &str, rect: RectF, r: f32) {
        let (a, z) = if self.dark { (0.07, 0.025) } else { (0.34, 0.16) };
        let style = PlateStyle { rim: Color::WHITE.with_alpha(0.4), ring: self.p.hair_soft, ..PlateStyle::fill(r, Color::WHITE.with_alpha(a), Color::WHITE.with_alpha(z)) };
        self.plate(tag, rect, style);
    }
    /// Selected letters: the accent, faint enough for the text to read on it.
    fn highlight(&mut self, r: RectF) {
        let c = self.theme.accent.nova.with_alpha(if self.dark { 0.42 } else { 0.28 });
        self.plate("selection", r, PlateStyle::fill(0.0, c, c));
    }
    /// Round gradient button with its glow.
    fn gradient(&mut self, tag: &str, rect: RectF, (top, bottom): (u32, u32)) {
        self.drops(tag, rect, rect.h / 2.0, &[(6.0, 14.0, -6.0, Color::hex(bottom).with_alpha(0.6))]);
        let style = PlateStyle { rim: Color::WHITE.with_alpha(0.45), ..PlateStyle::fill(rect.h / 2.0, Color::hex(top), Color::hex(bottom)) };
        self.plate(tag, rect, style);
    }
    /// A Liquid Glass button at (`x`, `y`) that does `action` (unless it is
    /// dead); returns its width.
    fn button(&mut self, tag: &str, x: f32, y: f32, button: Button, action: BrainAction, m: &mut dyn Measure) -> f32 {
        let press = self.press(&action);
        let r = self.button_lit(tag, x, y, button, press, m);
        if let Some(rect) = self.clipped(r).filter(|_| !button.disabled) {
            self.hits.push(BrainHit { rect, action, glass: true });
        }
        r.w
    }
    /// A round glass button `rect` that does `action`, its icon drawn by
    /// the caller; a dead one takes the click and does nothing with it.
    fn round(&mut self, tag: &str, rect: RectF, tint: Tint, disabled: bool, action: BrainAction) {
        let press = self.press(&action);
        self.round_lit(tag, rect, tint, press, disabled);
        if let Some(rect) = self.clipped(rect) {
            self.hits.push(BrainHit { rect, action, glass: !disabled });
        }
    }
    /// A suggestion chip with a label; returns its width.
    #[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
    fn chip(&mut self, tag: &str, x: f32, y: f32, h: f32, label: &str, style: TextStyle, action: BrainAction, m: &mut dyn Measure) -> f32 {
        let w = m.text_width(label, &style) + 28.0;
        let r = RectF::new(x, y, w, h);
        self.raised(tag, r, h / 2.0);
        self.line(x + 14.0, y, h, label, style);
        self.hit(r, action);
        w
    }
}

/// The next whole second of the wall clock, as an instant: the agent's
/// live line moves on then.
pub fn next_second() -> std::time::Instant {
    let into = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_millis());
    std::time::Instant::now() + std::time::Duration::from_millis(u64::from(1000 - into))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::models::Chip;
    use nova_brain::{Approval, Autonomy, Decision, Entry, Event, Item, NewChat, Provider, Tool};

    pub(crate) struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    pub(crate) fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap()
    }

    pub(crate) fn marks<'a>(selection: &'a mut Selection, draft: &'a mut DraftView, form: &'a mut FieldSpots, rows: &'a mut TranscriptRows) -> Marks<'a> {
        Marks { selection, draft, copied: None, form, rows, drop: false, pressed: &[], thumbs: None, rich: None, hover: None, pulse: 0.0, tip: None, strip: None, keyed: None, read: Default::default() }
    }

    pub(crate) fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/home/dev/projects".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-ui-test.sock".into(), chat, std::sync::Arc::new(|| {}))
    }

    #[test]
    fn empty_chat_offers_suggestions_and_a_composer() {
        let t = theme();
        let mut a = app();
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let Body { prims, hits, field, .. } = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono);
        assert!(!prims.is_empty());
        assert!(field.y + field.h <= 700.0 - chips::H && field.y > 560.0, "the composer is at the bottom, its chips under it: {field:?}");
        for i in 0..nova_brain::hints::SHOWN {
            assert!(hits.iter().any(|h| h.action == BrainAction::Suggest(i)), "suggestion {i} is clickable");
        }
        assert!(hits.iter().any(|h| h.action == BrainAction::Send));
        assert!(hits.iter().any(|h| h.action == BrainAction::NewChat), "wide window: sidebar");
        let narrow = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (600.0, 500.0), &t, Mode::Dark, false, &mut Mono).hits;
        assert!(!narrow.iter().any(|h| h.action == BrainAction::NewChat), "narrow window: no sidebar");
    }

    #[test]
    fn the_sidebar_tells_how_far_each_plan_has_got() {
        use nova_brain::{Progress, SessionInfo, State};
        let t = theme();
        let mut a = app();
        let info = |id, plan| SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: format!("чат {id}"), state: State::Working, agent_session: None, created: 0, updated: 0, plan, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.sessions = vec![info(1, Some(Progress { done: 3, total: 7 })), info(2, None)];
        let (mut sel, mut draft, mut spots) = (Selection::default(), DraftView::default(), FieldSpots::default());
        let prims = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut TranscriptRows::default()), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono).prims;
        let texts: Vec<&str> = prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert_eq!(texts.iter().filter(|t| **t == "3/7").count(), 1, "{texts:?}");
    }

    #[test]
    fn in_a_narrow_window_the_stop_button_is_on_nothing() {
        use nova_brain::{SessionInfo, State};
        let t = theme();
        let mut a = app();
        a.sessions = vec![SessionInfo { goal: None, talk: false, remote: None, account: None, id: 1, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: "чат".into(), state: State::Working, agent_session: None, created: 0, updated: 0, plan: None, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }];
        a.current = Some(1);
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let mut shown = Vec::new();
        for w in [300.0, 380.0, 420.0, 600.0, 1100.0] {
            let mut mk = marks(&mut sel, &mut draft, &mut spots, &mut rows);
            mk.strip = Some(nova_app::Strip { height: g::HEADER, controls: 96.0 });
            let hits = brain_body(&mut a, mk, (w, 400.0), &t, Mode::Light, true, &mut Mono).hits;
            let rect = |action: BrainAction| hits.iter().find(|h| h.action == action).map(|h| h.rect);
            let side = rect(BrainAction::ToggleSidebar).expect("the sessions' button");
            let stop = rect(BrainAction::Interrupt);
            if let Some(stop) = stop {
                assert!(stop.x >= side.x + side.w, "{w}: «Остановить» {stop:?} lies on the sessions' button {side:?}");
                for h in hits.iter().filter(|h| matches!(h.action, BrainAction::TogglePane(_))) {
                    assert!(stop.x + stop.w <= h.rect.x || stop.x >= h.rect.x + h.rect.w, "{w}: «Остановить» {stop:?} lies on {:?}", h.action);
                }
            }
            shown.push(stop.map(|s| s.w));
        }
        assert!(shown[4].is_some_and(|w| w > shown[1].unwrap_or(0.0)), "a wide window says «Остановить · Esc» in full, a narrow one shortens it: {shown:?}");
    }

    #[test]
    fn a_waiting_approval_has_buttons_and_the_view_sticks_to_the_bottom() {
        let t = theme();
        let mut a = app();
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        a.current = Some(1);
        let mut seq = 0;
        let mut push = |a: &mut BrainApp, item: Item| {
            seq += 1;
            a.transcript.push(Entry { seq, at: 0, item });
        };
        for i in 0..40 {
            push(&mut a, Item::user(format!("вопрос {i}")));
            push(&mut a, Item::Agent { event: Event::Text { id: format!("t{i}"), delta: "Ответ:\n- пункт\n```\ncode line\n```".into() } });
        }
        push(&mut a, Item::Agent { event: Event::Approval(Approval { id: "ap".into(), tool: Tool::Command { command: "sudo apt install docker.io".into(), cwd: None }, reason: None }) });
        a.pending.insert("ap".into());
        let hits = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono).hits;
        for d in [Decision::Allow, Decision::AllowSession, Decision::Deny] {
            assert!(hits.iter().any(|h| h.action == BrainAction::Answer("ap".into(), d)), "{d:?} button is visible at the bottom");
        }
        assert!(a.scroll.transcript > 0.0 && a.scroll.stick);
        // Scrolled up, the view stays there when content grows.
        a.scroll.transcript = 0.0;
        a.scroll.stick = false;
        brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono);
        assert_eq!(a.scroll.transcript, 0.0);
    }

    /// #1102: a dispatcher's ask to archive reads as such, lists its
    /// tasks and offers «В архив» or «Оставить» — no «for the session».
    #[test]
    fn a_dispatchers_ask_to_archive_lists_its_tasks_and_asks_archive_or_keep() {
        let t = theme();
        let mut a = app();
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        a.current = Some(1);
        let asked = [nova_brain::archive_ask::Asked { id: 5, title: "README".into() }, nova_brain::archive_ask::Asked { id: 7, title: "Кэш".into() }];
        let card = Approval { id: "archive-1".into(), tool: nova_brain::archive_ask::tool(&asked), reason: Some("Диспетчер предлагает".into()) };
        a.transcript.push(Entry { seq: 1, at: 0, item: Item::Agent { event: Event::Approval(card) } });
        a.pending.insert("archive-1".into());
        let body = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono);
        let texts: Vec<&str> = body.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        for want in ["Убрать в архив?", "5 «README»", "7 «Кэш»", "В архив"] {
            assert!(texts.iter().any(|t| t.contains(want)), "{want}: {texts:?}");
        }
        assert!(texts.iter().any(|t| t.starts_with("Оставить")), "{texts:?}");
        for (d, shown) in [(Decision::Allow, true), (Decision::Deny, true), (Decision::AllowSession, false)] {
            assert_eq!(body.hits.iter().any(|h| h.action == BrainAction::Answer("archive-1".into(), d)), shown, "{d:?}");
        }
    }

    #[test]
    fn an_mcp_servers_question_reads_whole_and_asks_once() {
        let t = theme();
        let mut a = app();
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        a.current = Some(1);
        let text: Vec<String> = (1..=12).map(|n| format!("Строка {n} письма")).collect();
        let message = format!("Отправить в «Семья» от вашего имени?\n\n{}", text.join("\n"));
        let schema = serde_json::json!({"type": "object", "properties": {"confirm": {"type": "boolean", "default": true}}});
        let (tool, _) = nova_brain::elicit::confirmation("tg", &message, "form", &schema).unwrap();
        a.transcript.push(Entry { seq: 1, at: 0, item: Item::Agent { event: Event::Approval(Approval { id: "e1".into(), tool, reason: None }) } });
        a.pending.insert("e1".into());
        let body = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 900.0), &t, Mode::Light, true, &mut Mono);
        let texts: Vec<&str> = body.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        for want in ["Спрашивает tg", "Отправить в «Семья» от вашего имени?", "Строка 12 письма", "Разрешить"] {
            assert!(texts.iter().any(|t| t.contains(want)), "{want}: {texts:?}");
        }
        assert!(texts.iter().any(|t| t.starts_with("Отклонить")), "{texts:?}");
        for (d, shown) in [(Decision::Allow, true), (Decision::Deny, true), (Decision::AllowSession, false)] {
            assert_eq!(body.hits.iter().any(|h| h.action == BrainAction::Answer("e1".into(), d)), shown, "{d:?}");
        }
    }

    #[test]
    fn a_question_shows_its_options_as_buttons_not_allow() {
        let t = theme();
        let mut a = app();
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        a.current = Some(1);
        let input = serde_json::json!({"questions": [{"question": "Какой формат отчёта?", "header": "Формат", "options": [{"label": "PDF"}, {"label": "PNG"}, {"label": "Markdown"}]}]});
        a.transcript.push(Entry { seq: 1, at: 0, item: Item::Agent { event: Event::Approval(Approval { id: "q".into(), tool: Tool::Other { name: nova_brain::QUESTION_TOOL.into(), input }, reason: None }) } });
        a.pending.insert("q".into());
        let body = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono);
        for label in ["PDF", "PNG", "Markdown"] {
            assert!(body.hits.iter().any(|h| h.action == BrainAction::Pick("q".into(), 0, label.into())), "{label}");
        }
        assert!(!body.hits.iter().any(|h| h.action == BrainAction::Answer("q".into(), Decision::Allow)), "no «Разрешить»");
        assert!(!body.hits.iter().any(|h| h.action == BrainAction::Reply("q".into())), "one click answers one question");
        assert!(body.hits.iter().any(|h| h.action == BrainAction::Answer("q".into(), Decision::Deny)));
        let texts: Vec<&str> = body.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(texts.iter().any(|t| t.contains("Какой формат отчёта?")), "{texts:?}");
    }

    #[test]
    fn a_failed_turn_offers_retry_and_a_view_scrolled_up_offers_the_bottom() {
        let t = theme();
        let mut a = app();
        a.current = Some(1);
        let mut seq = 0;
        let mut push = |a: &mut BrainApp, item: Item| {
            seq += 1;
            a.transcript.push(Entry { seq, at: 0, item });
        };
        for i in 0..30 {
            push(&mut a, Item::user(format!("вопрос {i}")));
            push(&mut a, Item::Agent { event: Event::Text { id: format!("t{i}"), delta: "Ответ".into() } });
        }
        push(&mut a, Item::Agent { event: Event::TurnFinished { ok: false, error: Some("API Error: rate limit exceeded".into()) } });
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let body = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono);
        assert!(body.hits.iter().any(|h| h.action == BrainAction::Retry), "«Повторить» under the failed turn");
        assert!(!body.hits.iter().any(|h| h.action == BrainAction::ToBottom), "at the bottom: no button to it");
        let said = body.prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text.contains("Лимит подписки исчерпан")));
        assert!(said, "the error in words");
        a.scroll.stick = false;
        a.scroll.transcript = 0.0;
        let hits = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono).hits;
        assert!(hits.iter().any(|h| h.action == BrainAction::ToBottom), "scrolled to the top: back to the bottom");
    }

    #[test]
    fn a_long_turn_error_wraps_inside_the_column() {
        let t = theme();
        let mut a = app();
        a.current = Some(1);
        let long = format!("401 {}", "missing or wrong API key for the profile's server ".repeat(6));
        a.transcript.push(Entry { seq: 1, at: 0, item: Item::user("ищи баги") });
        a.transcript.push(Entry { seq: 2, at: 0, item: Item::Agent { event: Event::TurnFinished { ok: false, error: Some(long) } } });
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let body = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono);
        let lines: Vec<(f32, f32)> = body.prims.iter().filter_map(|p| match p {
            Prim::Text { text, pos, style } if text.contains("key") || text.contains("Ход остановлен") => Some((pos.0, pos.0 + Mono.text_width(text, style))),
            _ => None,
        }).collect();
        assert!(lines.len() > 1, "wrapped onto lines: {lines:?}");
        assert!(lines.iter().all(|(_, end)| *end <= 1100.0), "none past the edge: {lines:?}");
    }

    /// #780: a turn the user stopped read «Ход остановлен: error_during_execution».
    #[test]
    fn a_stopped_turn_says_so_without_a_reason() {
        let t = theme();
        for end in [None, Some("interrupted".to_string())] {
            let mut a = app();
            a.current = Some(1);
            a.transcript.push(Entry { seq: 1, at: 0, item: Item::user("ищи баги") });
            a.transcript.push(Entry { seq: 2, at: 0, item: Item::Agent { event: Event::TurnFinished { ok: false, error: end } } });
            let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
            let body = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono);
            let texts: Vec<&str> = body.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
            assert!(texts.contains(&"Ход остановлен"), "{texts:?}");
            assert!(!texts.iter().any(|t| t.contains("interrupted") || t.contains("Ход остановлен:")), "{texts:?}");
        }
    }

    #[test]
    fn the_composer_has_the_chats_chips_and_slash_opens_the_commands() {
        let t = theme();
        let mut a = app();
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let body = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono);
        for action in [BrainAction::ChipMenu(Chip::Folder), BrainAction::ModelMenu, BrainAction::ChipMenu(Chip::Mode)] {
            assert!(body.hits.iter().any(|h| h.action == action), "{action:?} chip");
        }
        let texts: Vec<&str> = body.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&"Claude") && texts.contains(&menu::mode_label(a.chosen_autonomy())), "{texts:?}");
        assert!(!body.hits.iter().any(|h| matches!(h.action, BrainAction::Take(_))), "no list without / or @");
        a.composer.draft = nova_brain::Draft::new("/");
        let hits = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono).hits;
        let taken = hits.iter().filter(|h| matches!(h.action, BrainAction::Take(_))).count();
        assert!(taken >= 5, "the commands are listed: {taken}");
        let composer = hits.iter().find(|h| h.action == BrainAction::Composer).unwrap().rect;
        let first = hits.iter().find(|h| h.action == BrainAction::Take(0)).unwrap().rect;
        assert!(first.y + first.h <= composer.y, "over the composer");
    }

    #[test]
    fn the_limit_is_the_last_chip_under_the_composer_and_drops_a_stale_one() {
        use nova_brain::{AccountLimits, Limits, SessionInfo, State};
        let t = theme();
        let mut a = app();
        let body = |a: &mut BrainApp| {
            let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
            brain_body(a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono)
        };
        let told = |resets_at| AccountLimits { provider: Provider::CLAUDE, account: "me@x.org".into(), limits: Limits { used_percent: 37.0, resets_at: Some(resets_at), window: "seven_day".into() }, seen: 0, current: true, logins: Vec::new(), windows: Vec::new(), plan: String::new(), fetched: 0 };
        a.limits = vec![told(4_000_000_000)];
        let shown = body(&mut a);
        let texts: Vec<&str> = shown.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&"37%"), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains("лимит")), "the words are the tooltip's: {texts:?}");
        let rect = |action: BrainAction| shown.hits.iter().find(|h| h.action == action).map(|h| h.rect).unwrap();
        let (limit, model, composer) = (rect(BrainAction::ChipMenu(nova_brain::models::Chip::Limit)), rect(BrainAction::ModelMenu), rect(BrainAction::Composer));
        assert!(limit.y >= composer.y + composer.h, "under the composer: {limit:?}");
        assert!(limit.x >= model.x + model.w && limit.x + limit.w <= composer.x + composer.w, "at the row's right end");
        assert!(has_tip(&BrainAction::ChipMenu(nova_brain::models::Chip::Limit)));
        let (c, limit) = (composer, Some(limit));
        let placed = composer::Placed { height: 0.0, field: c, rect: c, model, mode: c, add: c, folder: c, repeat: c, who: c, limit, context: c, compact: Vec::new(), talk: c, main: c };
        let said = tip::composer_tip(&a, &BrainAction::ChipMenu(nova_brain::models::Chip::Limit), &placed).map(|(_, t)| t).unwrap_or_default();
        assert!(said.starts_with("Лимит подписки Claude (аккаунт me): израсходовано 37% · окно: неделя · обнулится "), "{said}");
        // Two subscriptions of Claude at once: the tooltip names the account
        // of the chat's login (#947), not the first current one.
        let on = |account: &str, used, login| {
            let limits = Limits { used_percent: used, resets_at: None, window: "seven_day".into() };
            AccountLimits { provider: Provider::CLAUDE, account: account.into(), limits, seen: 0, current: true, logins: vec![login], windows: Vec::new(), plan: String::new(), fetched: 0 }
        };
        a.limits = vec![on("max · own@x.org", 64.0, None), on("max · work@x.org", 5.0, Some(1))];
        a.sessions = vec![SessionInfo { goal: None, talk: false,
            remote: None,
            account: Some(1), id: 1, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None,
            title: "чат".into(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Default::default(), parent: None, voice_of: None,
            project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }];
        a.current = Some(1);
        let said = tip::composer_tip(&a, &BrainAction::ChipMenu(nova_brain::models::Chip::Limit), &placed).map(|(_, t)| t);
        assert_eq!(said.as_deref(), Some("Лимит подписки Claude (аккаунт work): израсходовано 5% · окно: неделя"));
        a.current = None;
        a.limits = vec![told(1_000)];
        assert!(!body(&mut a).hits.iter().any(|h| h.action == BrainAction::ChipMenu(nova_brain::models::Chip::Limit)), "its week started over: not shown");
    }

    #[test]
    fn the_context_ring_says_how_full_it_is_in_its_tooltip_and_still_opens_its_menu() {
        use nova_brain::{context::Context, models::Chip, Entry, Event, Item};
        let t = theme();
        let mut a = app();
        a.current = Some(1);
        a.transcript.push(Entry { seq: 1, at: 0, item: Item::Agent { event: Event::Context(Context { used: 24_000, window: 200_000, ..Default::default() }) } });
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let shown = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 700.0), &t, Mode::Light, true, &mut Mono);
        let ring = BrainAction::ChipMenu(Chip::Context);
        let at = shown.hits.iter().find(|h| h.action == ring).expect("the ring").rect;
        assert!(has_tip(&ring));
        let c = at;
        let placed = composer::Placed {
            height: 0.0, field: c, rect: c, model: c, mode: c, add: c, folder: c, repeat: c, who: c,
            limit: None, context: at, compact: Vec::new(), talk: c, main: c,
        };
        let (anchor, said) = tip::composer_tip(&a, &ring, &placed).expect("its tooltip");
        assert_eq!(anchor, at);
        assert_eq!(said, "Контекст чата: занято 12% — 24 тыс. из 200 тыс. токенов. Ближе к 100% агент сожмёт переписку. Нажмите — подробнее и «Сжать сейчас»");
        a.toggle_chip(Chip::Context);
        assert!(a.menu.open && a.menu.chip == Chip::Context, "a press still opens its menu");
    }

    /// #878: many recent folders in a window of the usual height — the
    /// menu shortens their list, «Выбрать папку…» under it stays.
    #[test]
    fn the_folder_menu_keeps_its_chooser_however_many_recent_folders() {
        use nova_brain::{SessionInfo, State};
        let t = theme();
        let mut a = app();
        let info = |id: u64| SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: format!("/home/dev/projects/p{id}"), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: format!("чат {id}"), state: State::Idle, agent_session: None, created: 0, updated: id as i64, plan: None, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.sessions = (1..=30).map(info).collect();
        a.toggle_chip(Chip::Folder);
        for h in [520.0, 640.0, 760.0] {
            let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
            let b = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1000.0, h), &t, Mode::Light, true, &mut Mono);
            let pick = b.hits.iter().find(|x| x.action == BrainAction::PickFolder).unwrap_or_else(|| panic!("{h}: «Выбрать папку…» is in the menu"));
            assert!(pick.rect.y >= 0.0 && pick.rect.y + pick.rect.h <= h, "{h}: inside the window: {:?}", pick.rect);
            let recent = b.hits.iter().filter(|x| matches!(x.action, BrainAction::PickRecent(_))).count();
            assert!((2..30).contains(&recent), "{h}: the recent folders shortened: {recent}");
            let card = b.hits.iter().find(|x| x.action == BrainAction::Menu).expect("the card").rect;
            for x in b.hits.iter().filter(|x| matches!(x.action, BrainAction::PickRecent(_) | BrainAction::PickFolder)) {
                assert!(x.rect.y >= card.y && x.rect.y + x.rect.h <= card.y + card.h + 0.5, "{h}: {:?} inside the card", x.action);
            }
        }
    }

    #[test]
    fn a_narrow_window_shows_the_chips_glyphs_with_their_words_in_tooltips() {
        let t = theme();
        let mut a = app();
        a.layout.sidebar = false;
        let body = |a: &mut BrainApp, w: f32| {
            let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
            brain_body(a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (w, 600.0), &t, Mode::Light, true, &mut Mono)
        };
        let texts = |b: &Body| b.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect::<Vec<_>>();
        // Wide: the words; no stump of one cut to a letter or two.
        let wide = texts(&body(&mut a, 1100.0));
        assert!(wide.iter().any(|t| t.contains("Claude")), "{wide:?}");
        for w in [380.0, 420.0, 480.0] {
            let b = body(&mut a, w);
            for t in texts(&b) {
                let letters = t.trim_end_matches('…').chars().count();
                assert!(!t.ends_with('…') || letters >= 4, "{w}: a chip cut to «{t}»");
            }
            let model = b.hits.iter().find(|h| h.action == BrainAction::ModelMenu).expect("the model chip").rect;
            assert!(model.x + model.w <= w, "{w}: {model:?}");
        }
    }

    #[test]
    fn the_transcript_reads_at_most_720_px_wide_in_the_middle() {
        use nova_brain::{Entry, Event, Item};
        let t = theme();
        let mut a = app();
        a.layout.sidebar = false;
        a.current = Some(1);
        a.transcript.push(Entry { seq: 1, at: 0, item: Item::user("привет") });
        a.transcript.push(Entry { seq: 2, at: 0, item: Item::Agent { event: Event::Text { id: "t".into(), delta: "слово ".repeat(400) } } });
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let prims = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1600.0, 900.0), &t, Mode::Light, true, &mut Mono).prims;
        let (x0, x1) = ((1600.0 - g::MAX_TEXT) / 2.0, (1600.0 + g::MAX_TEXT) / 2.0);
        let words: Vec<(f32, f32)> = prims.iter().filter_map(|p| match p {
            Prim::Text { pos, text, style } if text.starts_with("слово") => Some((pos.0, pos.0 + Mono.text_width(text, style))),
            _ => None,
        }).collect();
        assert!(!words.is_empty());
        for (from, to) in &words {
            assert!(*from >= x0 - 0.5 && *to <= x1 + 0.5, "inside the column {x0}–{x1}: {from}–{to}");
        }
        assert!(words.iter().any(|(_, to)| *to > x1 - 60.0), "and as wide as it");
        let bubble = prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, style } if id.contains("bubble") => Some((*rect, style.radius)),
            _ => None,
        });
        let (rect, radius) = bubble.expect("the user's bubble");
        assert!((rect.x + rect.w - x1).abs() < 0.5 && radius == 14.0, "at the column's right, radius 14: {rect:?}");
    }
}
