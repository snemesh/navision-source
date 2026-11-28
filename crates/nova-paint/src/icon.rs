// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
/// Line icons of the NovaOS shell (24×24 grid, 1.5 px stroke).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Icon {
    Wifi,
    Bluetooth,
    Headset,
    Mouse,
    Briefcase,
    Bed,
    User,
    /// A battery filled to the given percent.
    Battery(u8),
    Volume,
    /// The speaker crossed out: sound is off.
    VolumeOff,
    /// The speaker quiet: one wave; none at all at silence.
    VolumeLow,
    VolumeNone,
    /// The sun with dots for rays: dim.
    SunDim,
    Folder,
    Globe,
    Terminal,
    Code,
    Pulse,
    Gear,
    Spark,
    /// A CLI agent (the dock's launcher, Settings → Агенты, the monitor's
    /// agents): a hexagon with a dot in it, NovaOS's own glyph. It was drawn
    /// as a burst of rays, too close to Anthropic's mark for Claude; the
    /// name on the wire stays the old one, for the clients built before.
    #[cfg_attr(feature = "serde", serde(rename = "Claude"))]
    Agent,
    /// The busy ring of the agent indicator: its faint track, and its
    /// bright quarter turned by the given degrees.
    Ring,
    Arc(u16),
    /// The ring's part from the top, clockwise, this many degrees long: a
    /// countdown's time left.
    Sweep(u16),
    Grid,
    /// A window's «—»: off into the dock.
    Min,
    Max,
    Close,
    ChevronDown,
    ChevronUp,
    /// A line of a menu that opens a submenu.
    ChevronRight,
    Check,
    Keyboard,
    Sun,
    Moon,
    Focus,
    /// A painter's palette: the accent colour.
    Palette,
    /// A picture: the wallpaper.
    Image,
    /// Theme previews (full-colour images, colour argument ignored).
    ThemeSystem,
    ThemeLight,
    ThemeDark,
    /// File manager art (full colour): a folder in the given color, and a
    /// document page whose label band has the given color.
    FolderArt(u32),
    FileArt(u32),
    // Line icons of the file manager.
    Home,
    Clock,
    Server,
    Trash,
    ChevLeft,
    ChevRight,
    List,
    Columns,
    Split,
    Search,
    Eye,
    Edit,
    Copy,
    Plus,
    Monitor,
    /// A game controller: the game mode.
    Gamepad,
    /// A screen with the dock along its bottom, and with the top bar.
    Dock,
    TopBar,
    File,
    Download,
    /// Folder symbols of the file manager: a note (music), a film strip
    /// (video), two people (the public folder), a page layout (templates).
    Music,
    Film,
    Users,
    /// A git branch forking off: a session's worktree of its own.
    Worktree,
    Template,
    // Power menu of the top bar.
    Power,
    /// A mains plug: the computer runs off the mains.
    Plug,
    Restart,
    LogOut,
    /// A padlock: passwords.
    Lock,
    // Screenshots: the whole screen, a window, an area; the options.
    ShotScreen,
    ShotWindow,
    ShotArea,
    Pointer,
    Timer,
    // The screenshot editor's tools.
    MarkArrow,
    MarkOval,
    MarkBox,
    MarkLine,
    MarkPen,
    MarkText,
    MarkStep,
    MarkBlur,
    /// The spotlight: a light window in a dimmed square.
    MarkSpot,
    MarkCrop,
    /// «Разметка» itself: a picture with a pen over its corner.
    Markup,
    Undo,
    Redo,
    // The disk utility («Диски»): kinds of drives, then actions.
    /// A hard disk; an NVMe stick; a SATA SSD; a USB plug.
    Hdd,
    Nvme,
    Ssd,
    Usb,
    /// Three dots: a menu of more actions.
    More,
    Shield,
    /// A warning triangle.
    Alert,
    Eject,
    Play,
    Pause,
    /// Skip to the next track, back to the one before.
    Next,
    Previous,
    Wrench,
    Eraser,
    Resize,
    Gauge,
    /// A table: a partition table.
    Table,
    Restore,
    /// Attach files (the Помощник's composer).
    Paperclip,
    // Settings → Голос: stop a sample, the microphone, a key.
    Stop,
    Mic,
    Key,
    // The player's filled controls (music in the top bar).
    MediaPlay,
    MediaPause,
    MediaPrev,
    MediaNext,
    /// 👍 and 👎 of YouTube Music: a line, and filled once given.
    ThumbUp,
    ThumbDown,
    ThumbUpOn,
    ThumbDownOn,
    /// A favourite (the sound library): a star, and filled once given.
    Star,
    StarOn,
    // «Мониторинг»: the processor, a thermometer, a fan, a bolt (power), a memory stick.
    Cpu,
    Thermo,
    Fan,
    Bolt,
    Ram,
    /// A cloud: the Помощник's sessions on claude.ai.
    Cloud,
    /// A tree's branch in a row's square: the thread down its left and the
    /// twig off it on a rounded bend to the row's middle; `true`: the last
    /// row, where the thread ends in the bend. One picture, so the thread,
    /// bend and twig meet without a seam (`nova_raster::icons::branch`).
    // Last: the derived `Hash` (prints of frames) goes by the variant's
    // index, so a new icon goes at the end and the others keep theirs.
    Branch(bool),
    /// The microphone crossed out: the Помощник's paused microphone.
    MicOff,
    /// A tag: Files' tags.
    Tag,
    /// A phone: Settings → Телефон and the phones paired with it.
    Smartphone,
}
