// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Dispatcher settings view data; persistence stays in agentd, editing in the Settings app.
use crate::Field;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DispatcherModel {
    pub scopes: Vec<String>,
    pub scope: usize,
    pub scope_menu: bool,
    pub tab: usize,
    pub project: bool,
    pub busy: bool,
    /// The scope's meaning, in plain words.
    pub about: String,
    /// What the running Dispatcher has (or why nothing can be said), under the scope picker.
    pub state: Line,
    /// The service's state when it is not simply ready: old, down or loading.
    pub banner: Option<Box<Banner>>,
    /// Fields are read-only: the saved settings never came, the shown text is a draft.
    pub locked: bool,
    pub note: String,
    pub error: String,
    pub inherit: bool,
    /// Size of the inherited general rules, for the switch's subtitle.
    pub inherited: usize,
    pub auto: bool,
    pub fields: Vec<Field>,
    /// «Что получит Диспетчер» in launch order.
    pub recipe: Vec<Part>,
    /// What is unsaved, in words; empty when everything is saved.
    pub unsaved: String,
    /// The last save's revision and reason, once everything is saved.
    pub saved: String,
    pub roots: Vec<String>,
    pub knowledge: Vec<PathRow>,
    /// When the automatic search last ran.
    pub found_at: String,
    /// Skills and connections (boxed: the section models stay close in size).
    pub tools: Box<Tools>,
    pub ledger: Vec<GoalRow>,
    pub selected_goal: Option<u64>,
    pub goal_status: usize,
    pub panel_title: String,
    pub panel_lines: Vec<String>,
    pub next_history: bool,
    pub project_history: bool,
    pub skill_form: bool,
    /// «Настройка души» (boxed, as the other tabs' models).
    pub soul: Box<SoulView>,
    /// «Встроенные»: the built-in text, the person's edits over it and what a newer build did to them.
    pub built_in: Box<BuiltInView>,
    /// «Допуск на мой стол»: the user's consent and its record (boxed, as the other parts).
    pub desk: Box<DeskView>,
}

/// «Допуск на мой стол» (`nova_agent::user_desk`): whether a Dispatcher on autopilot may lend the user's own
/// desktop to its tasks without the consent window, since when, and the latest lends and their ends.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DeskView {
    /// The service told it: an older one knows no consent, and the row is not shown.
    pub shown: bool,
    pub on: bool,
    /// When it was turned on, on the wall clock («25.11 21:40»); empty while off.
    pub since: String,
    /// Lent now, one line each («Плавность — до 22:10: закрыть окно»).
    pub leases: Vec<String>,
    /// The record, newest first, a few lines.
    pub log: Vec<String>,
}

/// What the «Встроенные» tab shows; its text itself is the [`Input::BuiltIn`] field.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BuiltInView {
    /// The service gave the text: the tab can show and save it.
    pub ready: bool,
    /// A project's: read here, edited for all projects in «Все проекты».
    pub read_only: bool,
    pub autopilot: bool,
    pub hands: bool,
    /// «3 230 слов · 102 предложения».
    pub size: String,
    /// The person's edits over the base as the field has them now, with those this view does not show.
    pub edits: Vec<EditRow>,
    /// Saved edits whose place a newer build rewrote, in this variant: each waits for the person's choice.
    pub conflicts: Vec<Conflict>,
    /// Sentences the build changed since the edits were saved, away from them.
    pub elsewhere: usize,
    pub asking_reset: bool,
}

/// One edit over the base: a few words where it is, then what stood and what stands.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EditRow {
    pub title: String,
    pub was: Vec<String>,
    pub now: Vec<String>,
}

/// A saved edit a newer build left without its place: what the person edited, what the build has there, theirs.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Conflict {
    pub was: String,
    pub build: String,
    pub mine: String,
    /// Its neighbours are still there: «Оставить мою правку» puts it in their place.
    pub placeable: bool,
}

/// What the «Настройка души» tab shows: the soul in the window, the examples and the sheet of a page.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SoulView {
    /// The service gave the soul: the tab can show and save it.
    pub ready: bool,
    pub on: bool,
    /// Index in [`PROFILES`].
    pub profile: usize,
    /// The description differs from the profile's text.
    pub edited: bool,
    pub humor: usize,
    pub dark: bool,
    pub talk: usize,
    pub feminine: bool,
    pub inspire: bool,
    /// A project's own soul: `Some(false)` takes the general one; `None`: not a project.
    pub own_scope: Option<bool>,
    /// What the soul is now, in a few words, and what happens with a change.
    pub status: String,
    /// The profile's ready examples.
    pub pack: Vec<SampleRow>,
    /// The person's own examples.
    pub own: Vec<SampleRow>,
    /// «Как это звучит»: the chosen situation and its lines (for the person; never told to the model).
    pub situation: usize,
    pub heard: Vec<(String, String)>,
    pub sheet: Option<LinkSheet>,
}

/// One example as the window shows it: always plain text, never markup.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SampleRow {
    pub text: String,
    /// «оригинал», «наш перевод», «по мотивам», «от NovaOS» or the person's «добавлено вами».
    pub kind: String,
    pub source: String,
    pub url: String,
    pub shows: String,
    pub hidden: bool,
}

/// «Добавить по ссылке»: what the page gave, to pick from.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LinkSheet {
    pub busy: String,
    pub found: Vec<Found>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    pub text: String,
    pub picked: bool,
    /// Reads like an order to a model, not like a joke: shown with a warning, not picked.
    pub warning: bool,
}

pub const PROFILES: [&str; 4] = ["Игривая и язвительная", "Умный раздолбай", "Серьёзный академик", "Своя"];
pub const HUMORS: [&str; 3] = ["Почти нет", "В меру", "Острее"];
pub const TALKS: [&str; 3] = ["Меньше", "Как сейчас", "Больше"];
pub const SITUATIONS: [&str; 3] = ["Новость: CI упал", "«Что там с задачами?»", "Серьёзно: кончается место"];

/// What the Skills and Connections tabs show.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Tools {
    pub skill_groups: Vec<SkillGroup>,
    pub skill_sheet: Option<SkillSheet>,
    pub skill_reach: usize,
    pub availability: String,
    pub connections: Vec<ConnRow>,
    pub connections_note: String,
    pub server_form: bool,
    pub server_user: bool,
}

/// A coloured state: a dot, a title and a quiet subtitle.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub tone: Tone,
    pub title: String,
    pub sub: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Tone { #[default] Ok, Warn, Bad, Off }

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Banner {
    pub tone: Tone,
    pub title: String,
    pub lines: Vec<String>,
    pub actions: Vec<(String, DispatcherAction)>,
}

/// One part of the Dispatcher's launch text.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Part {
    pub title: String,
    pub sub: String,
    /// Characters, when the part is text.
    pub size: Option<usize>,
    pub action: Option<(String, DispatcherAction)>,
}

/// A knowledge path with what the disk says about it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PathRow {
    pub path: String,
    pub detail: String,
    pub found: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillGroup {
    pub title: String,
    pub hint: String,
    pub rows: Vec<SkillView>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillView {
    pub name: String,
    pub description: String,
    pub origin: String,
    pub claude: bool,
    pub codex: bool,
    pub editable: bool,
    /// Installed in this window: the running Dispatcher sees it after its next start.
    pub fresh: bool,
    /// Index in the page's flat skill list (for «Открыть»).
    pub index: usize,
}

/// «Добавить навык»: a source, where it goes, and what the check found.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillSheet {
    pub reach: usize,
    pub busy: String,
    pub staged: Vec<Line>,
    pub findings: Vec<String>,
    pub may_install: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnRow {
    pub name: String,
    pub detail: String,
    pub tone: Tone,
    pub tag: String,
    /// Switchable for this project: whether it is on.
    pub here: Option<bool>,
    /// Looks like a knowledge base: the Knowledge tab lists it too.
    pub knowledge: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GoalRow {
    pub id: u64,
    pub title: String,
    pub goal: String,
    pub criterion: String,
    pub status: String,
    pub history: Vec<String>,
    pub hidden: bool,
}

pub const TABS: [&str; 7] = ["Правила", "Встроенные", "Настройка души", "Знания", "Навыки", "Подключения", "Журнал"];
pub const TAB_RULES: usize = 0;
pub const TAB_BUILT_IN: usize = 1;
pub const TAB_SOUL: usize = 2;
pub const TAB_KNOWLEDGE: usize = 3;
pub const TAB_SKILLS: usize = 4;
pub const TAB_CONNECTIONS: usize = 5;
pub const TAB_LEDGER: usize = 6;
pub const REACHES: [&str; 3] = ["Только Диспетчеру", "Всем агентам проекта", "Мне везде"];
/// Ready beginnings for the reason of a change: the user finishes the sentence.
pub const REASONS: [&str; 4] = ["Уточнение после ошибки: ", "Новое правило работы: ", "Убираю устаревшее: ", "Переформулировал, смысл тот же"];

/// Stable field indexes also key the existing nova-edit form and caret hit zones (new ones go last).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    Rules, Additions, ProjectInstructions, Reason, RootPath, KnowledgePath, Goal, Criterion, GoalReason, SkillName, SkillText,
    SkillSource, ServerName, ServerTarget, SoulText, SoulExample, SoulLink, BuiltIn,
}
impl Input {
    pub const ALL: [Self; 18] = [Self::Rules, Self::Additions, Self::ProjectInstructions, Self::Reason, Self::RootPath,
        Self::KnowledgePath, Self::Goal, Self::Criterion, Self::GoalReason, Self::SkillName, Self::SkillText,
        Self::SkillSource, Self::ServerName, Self::ServerTarget, Self::SoulText, Self::SoulExample, Self::SoulLink, Self::BuiltIn];
    pub fn index(self) -> usize { self as usize }
    pub fn title(self) -> &'static str {
        match self {
            Self::Rules => "Правила Диспетчера", Self::Additions => "Правила Диспетчера (прежнее поле)",
            Self::ProjectInstructions => "Инструкции проекта", Self::Reason => "Причина изменения",
            Self::RootPath => "Папка навыков", Self::KnowledgePath => "Файл или папка",
            Self::Goal => "Цель", Self::Criterion => "Готово, когда", Self::GoalReason => "Причина решения",
            Self::SkillName => "Название навыка", Self::SkillText => "Инструкции навыка",
            Self::SkillSource => "Откуда навык", Self::ServerName => "Имя сервера", Self::ServerTarget => "Команда или адрес",
            Self::SoulText => "Описание души", Self::SoulExample => "Свой пример", Self::SoulLink => "Адрес страницы",
            Self::BuiltIn => "Встроенные правила Диспетчера",
        }
    }
    /// What an empty field shows: an example, not its own title again.
    pub fn placeholder(self) -> &'static str {
        match self {
            Self::Rules | Self::Additions => "Например: «Принимай задачу, только когда критерий готовности выполнен и есть доказательство».",
            Self::ProjectInstructions => "Например: «Отвечать по-русски. Тесты — рядом с модулем».",
            Self::Reason => "Почему меняете — например: «Диспетчер принимал задачи без проверки CI»",
            Self::RootPath => "/абсолютный/путь/к/папке/навыков",
            Self::KnowledgePath => "docs/ или путь от папки проекта",
            Self::Goal => "Что делаем", Self::Criterion => "Как поймём, что готово",
            Self::GoalReason => "Почему решение — например: «Проверил вживую, критерий выполнен»",
            Self::SkillName => "имя-навыка", Self::SkillText => "Когда применять навык и что делать",
            Self::SkillSource => "Папка, SKILL.md, архив, git-адрес или owner/repo@skill",
            Self::ServerName => "имя, например docs-search", Self::ServerTarget => "команда (npx …) или https://…",
            Self::SoulText => "Манера, а не реплики: обращение, темп, чем шутить и о чём нельзя",
            Self::SoulExample => "Шутка, острота или короткая байка, которая вам нравится",
            Self::SoulLink => "https://… — страница с шутками или цитатами",
            Self::BuiltIn => "Текст загружается…",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Inspect { Effective, Manager, Defaults }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DispatcherAction {
    ScopeMenu, Scope(usize), Tab(usize), Caret(Input, usize), Inherit(bool), Auto(bool),
    AddRoot, RemoveRoot(usize), AddKnowledge, RemoveKnowledge(usize),
    SaveRules, SaveProject, SaveKnowledge, Inspect(Inspect), History(bool), NextHistory,
    SelectGoal(u64), Status(usize), SaveGoal, ReopenGoal, OpenChat(u64), Refresh,
    CheckSkills, NewSkill, SaveSkill, EditSkill(usize), ClosePanel,
    /// Save whatever is unsaved in this scope, with one reason.
    Save,
    /// Forget the unsaved text of this scope.
    Discard,
    /// Put a ready beginning (`REASONS`) or, with `usize::MAX`, a summary of the changes into the reason.
    Reason(usize),
    /// Ask the service again.
    Retry,
    /// «Перезапустить службу…»: `false` asks, `true` confirms.
    RestartService(bool),
    /// The found knowledge paths become the manual list.
    ManualFromFound,
    OpenPath(usize),
    AddSkill, SkillReach(usize), StageSkill, InstallSkill(usize),
    ServerForm, ServerUser(bool), AddServer, Turn(usize, bool), OpenKit,
    /// «Настройка души»: these save at once, with the reason said for the person.
    SoulProfile(usize), SoulHumor(usize), SoulDark(bool), SoulTalk(usize), SoulFeminine(bool), SoulOn(bool), SoulInspire(bool),
    /// A project's own soul (`true`) or the general one.
    SoulOwnScope(bool),
    /// «Вернуть исходную душу».
    SoulReset,
    /// «Вернуть текст профиля»: the edited description goes back to the profile's.
    SoulTextBack,
    /// Hide or show a ready example; remove one of the person's.
    SoulHide(usize), SoulRemove(usize),
    /// Add the typed example; fetch the typed page once; pick a found text; add the picked; close the sheet.
    SoulAdd, SoulFetch, SoulPick(usize), SoulTake, SoulSheet(bool),
    /// «Как это звучит»: another situation.
    SoulSituation(usize),
    /// Open an example's source page.
    SoulSource(usize),
    /// «Встроенные»: show the variant with the autopilot on or off, with hands or without.
    BuiltInVariant { autopilot: bool, hands: bool },
    /// A newer build rewrote the place of saved edit `n` (of [`BuiltInView::conflicts`]): put the person's text there
    /// anyway, or take the build's.
    KeepMine(usize), TakeBuild(usize),
    /// Take edit `n` (of [`BuiltInView::edits`]) back out of the text.
    UndoEdit(usize),
    /// «Вернуть базовые правила…»: `false` asks, `true` confirms and saves.
    ResetBuiltIn(bool),
    /// The base against the edited text, or what the build changed since the edits were saved.
    CompareBase, BuildChanges,
    /// «Допуск на мой стол»: the user turns their consent on or off.
    DeskConsent(bool),
}
