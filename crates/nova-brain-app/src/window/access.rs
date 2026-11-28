// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник window for screen readers and agents: what each of its
//! actions is to a person ([`spec`], one row per action), and the text a
//! client may put in its fields — the message, the sidebar's search and
//! the «Профили» form; the project page's are `project_access`.

use crate::words::access as w;
use super::{BrainWindow, Focus};
use crate::ui::{BrainAction, TalkAction};
use nova_app::{
    access::{from_hits, Act, Node, Role, Spec},
    Cx, Prim, RectF,
};
use nova_brain::{models::Chip, profiles::FormField, search::Search, BrainApp, Decision, Draft};

impl BrainWindow {
    pub(super) fn access_nodes(&self, drawn: &[Prim]) -> Vec<Node> {
        let hits: Vec<(RectF, &BrainAction)> = self.hits.iter().map(|h| (if h.action == BrainAction::Composer { self.typing_area(h.rect) } else { h.rect }, &h.action)).collect();
        let draft_focused = self.focus == Focus::Draft && self.stop.is_none() && !self.app.profiles.open && !self.app.projects.open && !self.app.tasks.open && !self.search_has_keys();
        // The control Tab gave the keys to says so (`keyed`).
        let search_focused = self.search_has_keys();
        let mut nodes = from_hits(&hits, drawn, |a| {
            let s = spec(&self.app, draft_focused, a).map(|s| if *a == BrainAction::Search { s.focused(search_focused) } else { s });
            s.map(|s| if self.stop.as_ref() == Some(a) { s.focused(true) } else { s })
        });
        // The lines that are no control but say what goes on (`ui::said`).
        nodes.extend(self.said.iter().map(|s| Node::new(format!("Said({:?})", s.text), Role::Label, s.text.clone(), s.rect)));
        nodes
    }

    /// The composer's part between its buttons («+» at the left, «Разговор»
    /// and send at the right): where the text is, and where a click at the
    /// centre lands on the field.
    fn typing_area(&self, composer: RectF) -> RectF {
        let inside = |r: &RectF| r.x >= composer.x && r.x < composer.x + composer.w && r.y > composer.y && r.y < composer.y + composer.h;
        let mid = composer.x + composer.w / 2.0;
        let buttons = || self.hits.iter().filter(|h| h.action != BrainAction::Composer && inside(&h.rect)).map(|h| h.rect);
        let left = buttons().filter(|r| r.x + r.w <= mid).map(|r| r.x + r.w).fold(composer.x, f32::max);
        let right = buttons().filter(|r| r.x >= mid).map(|r| r.x).fold(composer.x + composer.w, f32::min);
        RectF::new(left, composer.y, right - left, composer.h)
    }

    /// Text and focus for the fields; the rest is a click at the centre.
    pub(super) fn access_do(&mut self, cx: &mut Cx, node: &Node, act: &Act) -> bool {
        let Some(action) = self.hits.iter().find(|h| format!("{:?}", h.action) == node.key).map(|h| h.action.clone()) else { return false };
        let app = &mut self.app;
        match (action, act) {
            (BrainAction::Composer, Act::Focus) => {
                self.focus = Focus::Draft;
                self.selection.clear();
            }
            (BrainAction::Composer, Act::SetValue(text)) => {
                self.focus = Focus::Draft;
                self.selection.clear();
                app.composer.draft = Draft::new(text);
            }
            (BrainAction::Search, Act::Focus) => {
                if app.search.is_none() {
                    app.search = Some(Search::default());
                }
                self.focus_search();
            }
            (BrainAction::Search, Act::SetValue(text)) => {
                app.set_search(text);
                self.focus_search();
            }
            (BrainAction::Project(a), act) => return self.project_access_do(cx, &a, act),
            (BrainAction::Board(a), act) => return self.board_access_do(cx, &a, act),
            (BrainAction::ProfileField(field), Act::Focus) => app.profiles.focus(field),
            (BrainAction::ProfileField(field), Act::SetValue(text)) => {
                app.profiles.focus(field);
                let Some(form) = app.profiles.form.as_mut() else { return false };
                *form.field_mut(field) = Draft::new(text);
            }
            _ => return false,
        }
        cx.redraw();
        true
    }
}

/// What an action of the window is to a person; `None` for the places
/// that only take the pointer (the transcript, the sidebar, a menu's
/// backdrop). `draft_focused`: the message field has the keys.
pub fn spec(app: &BrainApp, draft_focused: bool, a: &BrainAction) -> Option<Spec> {
    use Role::*;
    Some(match a {
        BrainAction::NewChat => Spec::named(Button, w::new_session()),
        BrainAction::Select(id) => {
            let title = app.sessions.iter().find(|s| s.id == *id).map(|s| s.title.trim()).filter(|t| !t.is_empty()).map_or_else(|| nova_brain::words::chat::new_chat().to_string(), nova_brain::title::shown);
            Spec::called(ListItem, title).selected(app.current == Some(*id) && !app.tasks_page_open()).value(row_state(app, *id))
        }
        BrainAction::ShowArchived(id) => {
            let found = (0..).map_while(|i| app.search_archived(i)).find(|s| s.id == *id);
            let title = found.map_or_else(String::new, |s| nova_brain::title::shown(&s.title));
            Spec::called(ListItem, w::restore(&title))
        }
        BrainAction::Close(_) => Spec::called(Button, w::archive_chat()),
        BrainAction::Asked(act) => crate::ui::asked::spec(app, act),
        BrainAction::TaskCard(act) => crate::ui::waiting::spec(app, act),
        BrainAction::Chat(act) => chat_spec(app, act),
        BrainAction::Tidy(act) => tidy_spec(app, act),
        BrainAction::Shelf(act) => crate::ui::shelf::spec(app, act),
        BrainAction::File(act) => match act {
            crate::ui::file_menu::FileAct::Open(_) => Spec::called(Role::MenuItem, crate::words::ui::open()),
            crate::ui::file_menu::FileAct::Show(_) => Spec::called(Role::MenuItem, crate::words::ui::show_in_files()),
            crate::ui::file_menu::FileAct::Copy(_) => Spec::called(Role::MenuItem, crate::words::side::copy_path()),
        },
        BrainAction::Edit(act) => Spec::called(Role::MenuItem, act.label()),
        BrainAction::Snooze(act) => super::snooze::spec(app, act),
        BrainAction::Erase(act) => super::erase::spec(app, act),
        BrainAction::Autopilot(act) => super::autopilot::spec(app, act),
        BrainAction::Forget(act) => super::forget::spec(app, act),
        BrainAction::ArchiveWork(act) => super::archive_work::spec(app, act),
        BrainAction::Aside(crate::ui::aside::AsideAct::Copy) => Spec::called(Button, crate::words::ui::aside_copy()),
        BrainAction::Aside(crate::ui::aside::AsideAct::Close) => Spec::called(Button, crate::words::ui::aside_close()),
        BrainAction::Queue(act) => {
            use crate::{ui::queued::QueueAct, words::queue as q};
            let text = |n: &u64| app.queued().0.iter().find(|m| m.n == *n).map_or_else(String::new, |m| m.text.clone());
            match act {
                QueueAct::Edit(n) => Spec::called(Button, q::edit()).value(text(n)),
                QueueAct::Now(n) => Spec::called(Button, q::now()).value(text(n)),
                QueueAct::Remove(n) => Spec::called(Button, q::remove()).value(text(n)),
                QueueAct::Resume => Spec::named(Button, q::resume()),
                // The card says what the queue does; its rows, their whole text.
                QueueAct::Card => Spec::called(Group, crate::ui::queued::head(app)),
                QueueAct::Row(n) => Spec::called(ListItem, text(n)).selected(app.composer.follow.editing() == Some(*n)),
            }
        }
        BrainAction::Summary(act) => {
            use crate::{ui::summary::SummaryAct, words::ui as w};
            match act {
                SummaryAct::Toggle => Spec::called(Button, w::summary()),
                SummaryAct::Refresh => Spec::called(Button, w::summary_refresh()),
                SummaryAct::Copy => Spec::called(Button, w::summary_copy()),
                SummaryAct::Close => Spec::called(Button, w::summary_close()),
                SummaryAct::Card => Spec::called(Group, w::summary()),
            }
        }
        BrainAction::Aside(crate::ui::aside::AsideAct::Carry) => Spec::called(Button, crate::words::ui::aside_carry()),
        BrainAction::React(i) => Spec::called(Button, crate::words::react::button(nova_brain::react::SET.get(*i)?.0)),
        // «Разрешить» is told but cannot be pressed through the
        // accessibility bus, which agents in their cage reach: a press
        // there would be the agent allowing its own request (as the
        // password window's, `nova-polkit-agent`). Refusing is anyone's.
        BrainAction::Answer(_, d) => Spec::named(Button, decision(*d)).disabled(*d != Decision::Deny),
        BrainAction::Pick(approval, at, label) => Spec::named(Button, label.as_str()).selected(app.picked(approval, *at, label)),
        BrainAction::Reply(_) => Spec::named(Button, w::reply()),
        BrainAction::Interrupt => Spec::named(Button, w::interrupt()),
        BrainAction::Stop => Spec::called(Button, w::stop_agent()),
        BrainAction::Rest(true) => Spec::called(Button, w::let_rest()),
        BrainAction::Rest(false) => Spec::called(Button, w::wake_up()),
        // What Enter and Ctrl+Enter do now, as its tooltip says.
        BrainAction::Send => Spec::called(Button, w::send()).value(crate::ui::tip::send_tip(app)),
        BrainAction::Suggest(_) => Spec::named(Button, w::hint()),
        BrainAction::CopyCode(..) => Spec::called(Button, w::copy_code()),
        BrainAction::OpenLink(_) => Spec::named(Link, w::link()),
        BrainAction::Preview(..) => Spec::named(Button, w::open_in_browser()),
        BrainAction::Profiles => Spec::named(Button, w::model_servers()),
        BrainAction::CloseProfiles => Spec::named(Button, w::close()),
        BrainAction::AddProfile => Spec::named(Button, w::add_agent()),
        // Turning full access on is the user's hand, never the bus's (as «Разрешить»).
        BrainAction::Sudo(on) => Spec::named(Role::Toggle, w::sudo_free()).checked(!on).disabled(*on),
        BrainAction::EditProfile(name) => Spec::named(Button, w::edit(name)),
        BrainAction::DeleteProfile(name) => Spec::named(Button, w::delete(name)),
        BrainAction::ProfileKind(kind) => Spec::named(Radio, format!("{kind:?}")).selected(app.profiles.form.as_ref().is_some_and(|f| f.kind == *kind)),
        BrainAction::ProfileField(field) => profile_field(app, *field),
        BrainAction::SaveProfile => Spec::named(Button, w::save()),
        BrainAction::CancelProfile => Spec::named(Button, w::cancel()),
        BrainAction::CheckProfile => Spec::named(Button, w::check_connection()),
        BrainAction::LookProfile(name) => Spec::named(Button, w::check(name)),
        BrainAction::ServerModel(name) => Spec::named(Button, w::model_of(name)),
        BrainAction::AssistantSettings => Spec::named(Button, w::assistant_settings()),
        BrainAction::Talk(TalkAction::Toggle) => Spec::called(Toggle, w::talk()).checked(app.talk.state.on()),
        BrainAction::Talk(TalkAction::Settings) => Spec::named(Button, w::voice_settings()),
        BrainAction::Talk(TalkAction::HintSeen) => Spec::named(Button, w::got_it()),
        BrainAction::Talk(TalkAction::Dismiss) => Spec::called(Button, w::close()),
        BrainAction::Talk(TalkAction::MicOn) => Spec::named(Button, crate::words::talk::mic_on_button()),
        BrainAction::Talk(TalkAction::Switch) => Spec::named(Button, crate::words::talk::switch_tip()),
        BrainAction::SignIn(_) => Spec::named(Button, crate::words::ui::sign_in()),
        BrainAction::Unattach(_) => Spec::called(Button, w::unattach()),
        BrainAction::Attach => Spec::named(MenuItem, w::attach()),
        BrainAction::Begin(_) => Spec::named(MenuItem, w::insert()),
        BrainAction::ChipMenu(Chip::Add) => Spec::called(Button, w::add()),
        BrainAction::Expand(key) if key.starts_with("agent:") => Spec::named(Button, w::subagent_steps()),
        BrainAction::Expand(key) if key.starts_with("shots:") => Spec::named(Button, w::more_shots()),
        BrainAction::Expand(key) if key.starts_with("work:") => Spec::named(Button, crate::words::steps::work()),
        BrainAction::Expand(_) => Spec::named(Button, w::show_whole()),
        BrainAction::Open(path) => Spec::named(Button, std::path::Path::new(path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned())),
        // The chips name what they choose and say what is chosen: the model,
        // and the agent, its CLI (#846). Whatever words are drawn there.
        BrainAction::ModelMenu => Spec::called(Button, w::chip(w::model(), &model_value(app))).value(model_value(app)),
        BrainAction::PickModel(_) => Spec::named(MenuItem, w::model()),
        BrainAction::PickEffort(_) => Spec::named(MenuItem, w::effort()),
        // A menu's items are named by the words drawn on them.
        BrainAction::PickAutonomy(_) => Spec::named(MenuItem, w::mode()),
        BrainAction::ChipMenu(Chip::Mode) => Spec::named(Button, w::permission_mode()),
        BrainAction::ChipMenu(Chip::Folder) => Spec::named(Button, w::chat_folder()),
        BrainAction::ChipMenu(Chip::Repeat) => Spec::named(Button, w::repeat()),
        BrainAction::ChipMenu(Chip::Who) => Spec::called(Button, w::chip(w::agent_cli(), &app.who_label())).value(app.who_label()),
        BrainAction::ChipMenu(Chip::Model) => Spec::named(Button, w::model()),
        BrainAction::ChipMenu(Chip::Context) => {
            let share = app.context().map_or_else(String::new, |c| format!("{:.0}%", nova_brain::context::share(&c)));
            Spec::named(Button, nova_brain::words::context::caption()).value(share)
        }
        BrainAction::Compact => Spec::named(Button, nova_brain::words::context::compact_now()),
        BrainAction::Flyout(f @ nova_brain::models::Flyout::Effort) => Spec::named(MenuItem, w::effort()).checked(app.menu.flyout == Some(*f)),
        BrainAction::Who(target) => {
            let who = app.whos().into_iter().find(|w| w.target() == *target);
            Spec::named(MenuItem, who.as_ref().map_or("", |w| &w.name)).checked(who.is_some_and(|w| w.on))
        }
        BrainAction::PickRecent(_) => Spec::named(MenuItem, w::folder()),
        BrainAction::PickHost(host) => {
            let on = nova_brain::remote::of(&app.new_chat.cwd).map(|r| r.host) == host.as_deref();
            Spec::called(MenuItem, host.clone().unwrap_or_else(|| crate::words::ui::this_computer().into())).checked(on)
        }
        BrainAction::PickFolder => Spec::named(MenuItem, w::pick_folder()),
        BrainAction::RemakeFolder => Spec::named(Button, crate::words::folder::remake_folder()),
        BrainAction::TakeDesk => Spec::named(Button, crate::ui::user_desk::take_back_words()),
        BrainAction::ChipMenu(Chip::Limit) => {
            let share = crate::ui::limit::share_of(app).unwrap_or_default();
            Spec::called(Button, w::limit()).value(share)
        }
        BrainAction::RefreshLimits => Spec::named(MenuItem, nova_brain::words::limits::refresh()),
        BrainAction::Take(_) => Spec::named(MenuItem, w::option()),
        BrainAction::Search => Spec::called(SearchField, w::search()).value(app.search_query()).focused(app.search.is_some()),
        BrainAction::ToBottom => Spec::called(Button, w::to_bottom()),
        BrainAction::Retry => Spec::named(Button, w::retry()),
        BrainAction::CancelResume => Spec::named(Button, w::cancel_resume()),
        BrainAction::Said(text) => Spec::called(Label, text.clone()),
        BrainAction::ToggleSidebar => Spec::called(Toggle, w::sidebar()).checked(app.layout.sidebar),
        BrainAction::TogglePane(id) => Spec::called(Toggle, crate::ui::pane_title(*id)).checked(app.layout.is_open(*id)),
        // The terminal's screen is a field whose value is what it shows:
        // the agent reads it in the tree.
        BrainAction::Pane(id, what) if *id == crate::ui::TERMINAL && what == crate::ui::TERMINAL_SCREEN => {
            let text = app.terminals.tab().map(|t| t.session.screen().view().rows.iter().map(|r| r.text()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
            Spec::called(TextField, w::terminal()).value(text.trim_end()).focused(app.terminals.focused)
        }
        BrainAction::Pane(id, what) => {
            let name = crate::ui::pane_name(app, *id, what);
            match crate::ui::pane_own(app, *id, what) {
                crate::ui::PaneOwn::Button => Spec::named(Button, name),
                crate::ui::PaneOwn::Switch(on) => Spec::named(Toggle, name).checked(on),
                crate::ui::PaneOwn::Text => Spec::named(Role::Label, name),
            }
        }
        BrainAction::Work(act) => Spec::named(Button, act.label()),
        BrainAction::Composer => Spec::called(TextField, w::message()).value(app.composer.draft.text()).focused(draft_focused),
        // A group's history is shut by default: in the set means open.
        BrainAction::Fold(f @ (nova_brain::tree::Fold::History(_) | nova_brain::tree::Fold::Hidden)) => Spec::called(Toggle, fold_name(f)).checked(app.sidebar.folds.is_folded(f)),
        BrainAction::Fold(f) => Spec::called(Toggle, fold_name(f)).checked(!app.sidebar.folds.is_folded(f)),
        BrainAction::Dispatcher => Spec::called(Button, w::tasks()).checked(app.tasks_page_open()),
        BrainAction::Tasks(a) => super::tasks_page::spec(app, a),
        BrainAction::Kit(a) => super::kit::spec(app, a),
        BrainAction::Reclaim(a) => super::reclaim_page::spec(app, a),
        BrainAction::Board(a) => return super::board_page::spec(app, a),
        BrainAction::History(h) => crate::ui::sidebar::history::spec(&app.pasts, h),
        BrainAction::Cloud(c) => crate::ui::cloud::spec(app, c),
        BrainAction::Group(g) => crate::ui::sidebar::arrange::spec(g),
        BrainAction::Project(a) => return super::project_access::spec(app, a),
        // A card over the transcript: its words read as one panel.
        BrainAction::Plan => Spec::new(Group),
        BrainAction::Output(_, text) => Spec::called(Label, text.as_str()),
        BrainAction::Note(n) => crate::ui::note::spec(app, n),
        // Where one run ends and the next begins, and when (#847).
        BrainAction::RunMark(label) => Spec::called(Label, label.as_str()),
        BrainAction::Menu | BrainAction::CloseMenu | BrainAction::Transcript | BrainAction::Sidebar | BrainAction::ResizeSidebar => return None,
    })
}

/// The model chip's value: its words as drawn, «Opus 5.5 · Высокое».
fn model_value(app: &BrainApp) -> String {
    match crate::ui::chip_words(app) {
        (model, Some(effort)) => format!("{model} · {effort}"),
        (model, None) => model,
    }
}

fn fold_name(f: &nova_brain::tree::Fold) -> String {
    match f {
        nova_brain::tree::Fold::Group(group) => group.title.clone(),
        nova_brain::tree::Fold::Tasks(_) => w::dispatcher_tasks().into(),
        nova_brain::tree::Fold::History(group) => w::history(&group.title),
        nova_brain::tree::Fold::Hidden => w::project_archive().into(),
    }
}

fn decision(d: Decision) -> &'static str {
    match d {
        Decision::Allow => w::allow(),
        Decision::AllowSession => w::allow_session(),
        Decision::Deny => w::deny(),
    }
}

/// A field of the «Профили» form; the API key is told as a password is.
fn profile_field(app: &BrainApp, field: FormField) -> Spec {
    let form = app.profiles.form.as_ref();
    let focused = app.profiles.open && form.is_some_and(|f| f.focus == field);
    let role = if field == FormField::Key { Role::PasswordField } else { Role::TextField };
    let text = form.map(|f| f.field(field).text().to_owned()).unwrap_or_default();
    Spec::called(role, field.label()).value(text).focused(focused)
}

/// «Освободить место» and its report ([`crate::ui::tidy`]).
fn tidy_spec(app: &BrainApp, act: &crate::ui::tidy::TidyAct) -> Spec {
    use crate::ui::tidy::TidyAct as A;
    use nova_brain::words::tidy as t;
    match act {
        A::Finished(_) => Spec::called(Role::MenuItem, t::menu_finished()),
        A::Press(press) => {
            let line = app.tidy_lines().into_iter().find(|l| l.press.as_ref() == Some(press));
            Spec::called(Role::MenuItem, line.map_or_else(String::new, |l| l.text))
        }
        A::Info(text) => Spec::called(Role::Label, text.clone()),
    }
}

/// A chat's menu and name ([`crate::ui::chat_menu`]).
fn chat_spec(app: &BrainApp, act: &crate::ui::chat_menu::ChatAct) -> Spec {
    use crate::ui::chat_menu::ChatAct as A;
    use crate::words::side as s;
    match act {
        A::Menu(_) => Spec::called(Role::Button, s::chat_menu()),
        A::Rename(_) => Spec::called(Role::MenuItem, s::rename()),
        A::Folder(_) => Spec::called(Role::MenuItem, s::open_folder()),
        A::CopyTitle(_) => Spec::called(Role::MenuItem, s::copy_title()),
        A::CopyPath(_) => Spec::called(Role::MenuItem, s::copy_path()),
        A::Beside(_) => Spec::called(Role::MenuItem, s::open_beside()),
        A::Review(_) => Spec::called(Role::MenuItem, nova_brain::words::tidy::menu_review()),
        A::CloseCheck(_) => Spec::called(Role::MenuItem, nova_brain::words::tidy::menu_close_check()),
        A::Close(_) => Spec::called(Role::MenuItem, w::archive_chat()),
        A::Field => Spec::called(Role::TextField, s::name_hint()),
        A::Ide(_, i) => Spec::called(Role::Button, crate::words::ui::open_in(app.changes.files.ides().get(*i).map_or("IDE", |ide| ide.name))),
        A::Edit(_) => Spec::called(Role::Button, crate::words::ui::files_edit()),
    }
}

/// What a chat's mark in the sidebar says, in words: at work, waiting for
/// the user, done or gone wrong while unwatched; nothing when idle.
fn row_state(app: &BrainApp, id: u64) -> String {
    let unseen = &app.sidebar.unseen;
    let session = app.sessions.iter().find(|s| s.id == id);
    let word = match session.map(|s| s.state) {
        _ if session.is_some_and(nova_brain::SessionInfo::waits_for_user) => w::chat_waiting(),
        Some(nova_brain::State::Working) => w::chat_working(),
        _ if session.is_some_and(|s| s.resume_at.is_some()) => w::chat_resumes(),
        _ if unseen.failed(id) => w::chat_failed(),
        _ if unseen.has(id) => w::chat_done(),
        _ if unseen.back(id) => w::chat_back(),
        _ => return String::new(),
    };
    word.to_string()
}

#[cfg(test)]
mod tests {
    use super::super::{tests::draw, tests::window, Launch};
    use super::*;
    use nova_app::App;
    use nova_brain::{Provider, SessionInfo, State};

    fn session(id: u64, title: &str) -> SessionInfo {
        serde_json::from_value(serde_json::json!({ "id": id, "provider": Provider::CLAUDE, "cwd": "/srv", "title": title, "state": State::Idle })).unwrap()
    }

    #[test]
    fn what_lets_an_agent_do_more_is_not_pressed_through_the_bus() {
        // Agents in their cage reach the accessibility bus (`ui_tree`): a
        // press of «Разрешить» there was the agent allowing itself.
        let (w, _) = window("access-allow", &Launch::default());
        let of = |a: BrainAction| spec(&w.app, false, &a).unwrap().disabled;
        assert!(of(BrainAction::Answer("ap".into(), Decision::Allow)));
        assert!(of(BrainAction::Answer("ap".into(), Decision::AllowSession)));
        assert!(!of(BrainAction::Answer("ap".into(), Decision::Deny)), "refusing is anyone's");
        assert!(of(BrainAction::Sudo(true)), "full access is turned on by hand");
        assert!(!of(BrainAction::Sudo(false)));
        use crate::ui::TasksAction;
        assert!(of(BrainAction::Tasks(TasksAction::Answer(1, "ap".into(), Decision::Allow))));
        assert!(!of(BrainAction::Tasks(TasksAction::Answer(1, "ap".into(), Decision::Deny))));
    }

    #[test]
    fn the_composer_send_and_chats_are_there_by_name() {
        let (mut w, f) = window("access-nodes", &Launch::default());
        w.app.sessions = vec![session(1, "Почини сборку"), session(2, "Обзор PR")];
        w.app.current = Some(2);
        w.app.composer.draft = Draft::new("привет");
        let prims = draw(&mut w, &f);
        let nodes = w.access(&prims);
        let find = |label: &str| nodes.iter().find(|n| n.label == label).unwrap_or_else(|| panic!("{label} in {:#?}", nodes.iter().map(|n| (&n.label, n.role)).collect::<Vec<_>>()));
        let composer = find(w::message());
        assert_eq!((composer.role, composer.value.as_deref(), composer.focused), (Role::TextField, Some("привет"), true));
        assert_eq!(find(w::send()).role, Role::Button);
        let chat = find("Обзор PR");
        assert_eq!((chat.role, chat.selected), (Role::ListItem, true));
        assert!(!find("Почини сборку").selected);
        assert_eq!(find(w::search()).role, Role::SearchField);
        // The mode chip, named by the mode it shows.
        assert_eq!(find("Спрашивать").role, Role::Button);
        // A click at a node's centre reaches its own action.
        for n in &nodes {
            let hit = super::super::under(&w.hits, n.centre()).map(|h| format!("{:?}", h.action));
            assert_eq!(hit.as_deref(), Some(n.key.split('#').next().unwrap()), "{}", n.label);
        }
    }

    #[test]
    fn a_chat_the_limit_stopped_reads_its_line_and_its_mark() {
        use nova_brain::{Entry, Event, Item};
        let (mut w, f) = window("access-limit", &Launch::default());
        let mut chat = session(1, "Почини тесты");
        chat.resume_at = Some(4_102_444_800_000);
        w.app.sessions = vec![chat];
        w.app.current = Some(1);
        let resumed = Item::User { relayed: false, aloud: None, delivery: None,
            text: "go on".into(), attachments: vec![], source: Some(nova_brain::RESUMED.into()), aside: None, reaction: None };
        let stop = || Item::Agent { event: Event::TurnFinished { ok: false, error: Some("You've hit your limit".into()) } };
        let limited = || Item::Agent { event: Event::Limited { resets_at: None } };
        let items = [Item::user("почини тесты".to_string()), limited(), stop(), resumed, limited(), stop()];
        w.app.transcript = items.into_iter().enumerate().map(|(i, item)| Entry { seq: i as u64 + 1, at: 0, item }).collect();
        let prims = draw(&mut w, &f);
        let nodes = w.access(&prims);
        let labels: Vec<(&str, Role)> = nodes.iter().map(|n| (n.label.as_str(), n.role)).collect();
        assert!(labels.iter().any(|(l, r)| l.starts_with("Продолжу ") && *r == Role::Label), "{labels:#?}");
        assert!(labels.iter().any(|(l, r)| l.starts_with(nova_brain::words::chat::resumed()) && *r == Role::Label), "{labels:#?}");
        assert!(labels.iter().any(|(l, r)| *l == w::cancel_resume() && *r == Role::Button), "{labels:#?}");
    }

    #[test]
    fn a_client_types_the_message_and_searches() {
        let (mut w, f) = window("access-set", &Launch::default());
        w.app.sessions = vec![session(1, "Почини сборку")];
        let prims = draw(&mut w, &f);
        let nodes = w.access(&prims);
        let composer = nodes.iter().find(|n| n.label == w::message()).expect("the composer").clone();
        let mut cx = Cx::default();
        assert!(w.access_act(&mut cx, &composer, &Act::SetValue("ls -la".into())));
        assert_eq!(w.app.composer.draft.text(), "ls -la");
        assert!(cx.redraws());
        let search = nodes.iter().find(|n| n.label == w::search()).unwrap().clone();
        assert!(w.access_act(&mut cx, &search, &Act::SetValue("сбор".into())));
        assert_eq!(w.app.search_query(), "сбор");
        let prims = draw(&mut w, &f);
        let send = w.access(&prims).into_iter().find(|n| n.label == w::send()).expect("a message to send");
        assert!(!w.access_act(&mut cx, &send, &Act::Click), "a button is clicked at its centre by the toolkit");
    }

    #[test]
    fn the_queue_is_a_card_of_rows_and_send_tells_what_enter_does() {
        let (mut w, f) = window("access-queue", &Launch::default());
        let mut s = session(1, "Почини сборку");
        s.state = State::Working;
        s.queued = vec![nova_brain::queue::Queued { delivery: None, n: 1, text: "И прогони тесты\nпотом clippy".into(), attachments: vec![], aside: None, reaction: None }];
        w.app.sessions = vec![s];
        w.app.current = Some(1);
        w.app.composer.draft = Draft::new("поправка");
        let prims = draw(&mut w, &f);
        let nodes = w.access(&prims);
        let all = || nodes.iter().map(|n| (n.label.as_str(), n.role)).collect::<Vec<_>>();
        let fields = nodes.iter().filter(|n| n.role == Role::TextField).count();
        assert_eq!(fields, 1, "the card is not a second message field: {:#?}", all());
        let card = nodes.iter().find(|n| n.role == Role::Group && n.label == crate::words::queue::queue_head());
        assert!(card.is_some(), "the card says what the queue does: {:#?}", all());
        let row = nodes.iter().find(|n| n.role == Role::ListItem && n.label == "И прогони тесты\nпотом clippy");
        assert!(row.is_some(), "a row reads its whole text: {:#?}", all());
        let send = nodes.iter().find(|n| n.label == w::send()).expect("send");
        assert_eq!(send.value.as_deref(), Some(crate::words::queue::tip_steer()), "Enter steers, Ctrl+Enter queues");
        for n in &nodes {
            let hit = super::super::under(&w.hits, n.centre()).map(|h| format!("{:?}", h.action));
            assert_eq!(hit.as_deref(), Some(n.key.split('#').next().unwrap()), "{}", n.label);
        }
    }

    #[test]
    fn a_runs_mark_is_a_label_and_a_press_on_it_still_selects() {
        let (mut w, f) = window("access-run-mark", &Launch::default());
        w.app.sessions = vec![session(1, "Ревью новых PR")];
        w.app.current = Some(1);
        let run = nova_brain::Item::said_by(nova_brain::repeat::SOURCE, "[повтор · запуск 7 · каждый час]\nНайди баги.");
        w.app.transcript.push(nova_brain::Entry { seq: 1, at: 0, item: nova_brain::Item::user("Найди баги.") });
        w.app.transcript.push(nova_brain::Entry { seq: 2, at: 0, item: run });
        let prims = draw(&mut w, &f);
        let nodes = w.access(&prims);
        let mark = nodes.iter().find(|n| n.role == Role::Label && n.label == "Запуск 7");
        let all = || nodes.iter().map(|n| (n.label.as_str(), n.role)).collect::<Vec<_>>();
        let mark = mark.unwrap_or_else(|| panic!("the run's mark in the tree: {:#?}", all())).clone();
        let mut cx = Cx::default();
        w.focus = Focus::Draft;
        w.press(&mut cx, mark.centre(), 1, false);
        assert!(w.focus == Focus::Transcript, "a press on the mark is a press in the transcript");
    }
}
