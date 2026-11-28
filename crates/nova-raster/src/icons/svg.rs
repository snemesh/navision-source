// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The SVG source of each [`Icon`]: line icons drawn in the colour asked
//! for, full-colour art (theme previews, folders, files) and the drawn
//! ones (a battery's level, a ring's sweep).

use nova_paint::Icon;

/// One channel of `c` (at bit `shift`) scaled by `k` toward black (`k` < 1)
/// or, mixed by `w`, toward white.
fn channel(c: u32, shift: u32, k: f32, w: f32) -> u32 {
    let v = ((c >> shift) & 0xFF) as f32 * k;
    ((v + (255.0 - v) * w).round().clamp(0.0, 255.0) as u32) << shift
}

/// `c` darkened to `k` of itself, then mixed toward white by `w`, as `#RRGGBB`.
fn shade(c: u32, k: f32, w: f32) -> String {
    format!("#{:06X}", channel(c, 16, k, w) | channel(c, 8, k, w) | channel(c, 0, k, w))
}

/// A folder in colour `c`: the back with its tab a shade deeper, the front
/// lit from above (white at its top edge, `c` at its foot) with a bright
/// lip and a faint rim, in a 64 × 52 box centred in the icon's square. A
/// symbol over the front (a standard folder's) is the app's own icon.
fn folder_svg(c: u32) -> String {
    let back = shade(c, 0.80, 0.0);
    let back_top = shade(c, 0.88, 0.08);
    let top = shade(c, 1.0, 0.42);
    let mid = shade(c, 1.0, 0.12);
    let foot = shade(c, 0.94, 0.0);
    let rim = shade(c, 0.62, 0.0);
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><svg width="24" height="24" viewBox="0 0 64 52"><defs><linearGradient id="b" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{back_top}"/><stop offset="1" stop-color="{back}"/></linearGradient><linearGradient id="f" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{top}"/><stop offset=".35" stop-color="{mid}"/><stop offset="1" stop-color="{foot}"/></linearGradient></defs><path d="M4 9.5a5 5 0 0 1 5-5h13.6a4.5 4.5 0 0 1 3.3 1.4L29 9h26a5 5 0 0 1 5 5v29a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5z" fill="url(#b)"/><path d="M8 13.5h48" stroke="#fff" stroke-opacity=".35" stroke-width="1" stroke-linecap="round"/><path d="M4 19a4.5 4.5 0 0 1 4.5-4.5h47A4.5 4.5 0 0 1 60 19v24a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5z" fill="url(#f)"/><path d="M4 19a4.5 4.5 0 0 1 4.5-4.5h47A4.5 4.5 0 0 1 60 19v24a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5z" fill="none" stroke="{rim}" stroke-opacity=".28" stroke-width=".8"/><path d="M8.5 15.3h47" stroke="#fff" stroke-opacity=".9" stroke-width="1.2" stroke-linecap="round"/></svg></svg>"##
    )
}

/// A document page with its corner folded, three faint lines of text and
/// a rounded band in colour `c` (the app writes the type on it), in a
/// 52 × 60 box centred in the icon's square.
fn file_svg(c: u32) -> String {
    let band_top = shade(c, 1.0, 0.12);
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><svg width="24" height="24" viewBox="0 0 52 60"><defs><linearGradient id="p" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#F1F3FA"/></linearGradient><linearGradient id="k" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{band_top}"/><stop offset="1" stop-color="#{c:06X}"/></linearGradient></defs><path d="M10 3h21.5L47 18.5V52a5 5 0 0 1-5 5H10a5 5 0 0 1-5-5V8a5 5 0 0 1 5-5z" fill="url(#p)" stroke="#28286E" stroke-opacity=".16" stroke-width=".9"/><path d="M31.5 3v10.5a5 5 0 0 0 5 5H47" fill="#E4E7F3" stroke="#28286E" stroke-opacity=".16" stroke-width=".9" stroke-linejoin="round"/><path d="M12 22h13M12 27h22M12 32h17" stroke="#28286E" stroke-opacity=".13" stroke-width="2" stroke-linecap="round"/><rect x="9" y="38" width="33" height="12.5" rx="3.5" fill="url(#k)"/></svg></svg>"##
    )
}

/// SVG source of each icon; the enum itself is in `nova-paint`, shared
/// with the chrome.
pub(super) trait Svg {
    fn image(self) -> Option<String>;
    fn paths(self) -> &'static str;
}

impl Svg for Icon {
    /// Complete SVG documents for full-colour images.
    fn image(self) -> Option<String> {
        Some(match self {
            Icon::FolderArt(c) => return Some(folder_svg(c)),
            Icon::FileArt(c) => return Some(file_svg(c)),
            Icon::ThemeSystem => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><clipPath id="c"><circle cx="12" cy="12" r="12"/></clipPath></defs><g clip-path="url(#c)"><rect width="24" height="24" fill="#F4F6FF"/><path d="M24 0V24H0z" fill="#23264A"/></g></svg>"##,
            Icon::ThemeLight => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><linearGradient id="g" x1="0.3" y1="0" x2="0.7" y2="1"><stop offset="0" stop-color="#FFFFFF"/><stop offset="1" stop-color="#D9E1FF"/></linearGradient></defs><circle cx="12" cy="12" r="12" fill="url(#g)"/></svg>"##,
            Icon::ThemeDark => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><linearGradient id="g" x1="0.3" y1="0" x2="0.7" y2="1"><stop offset="0" stop-color="#3B4086"/><stop offset="1" stop-color="#12142B"/></linearGradient></defs><circle cx="12" cy="12" r="12" fill="url(#g)"/></svg>"##,
            _ => return None,
        }.to_owned())
    }

    fn paths(self) -> &'static str {
        match self {
            Icon::Wifi => r#"<path d="M2 8.8a15 15 0 0 1 20 0"/><path d="M5 12.5a10 10 0 0 1 14 0"/><path d="M8.5 16a5 5 0 0 1 7 0"/><path d="M12 19.5h.01"/>"#,
            Icon::Bluetooth => r#"<path d="m7 7 10 10-5 5V2l5 5L7 17"/>"#,
            Icon::Headset => r#"<path d="M3 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a9 9 0 0 1 18 0v7a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3"/>"#,
            Icon::Mouse => r#"<rect x="6" y="2" width="12" height="20" rx="6"/><path d="M12 6v4"/>"#,
            Icon::Briefcase => r#"<rect width="20" height="14" x="2" y="7" rx="2"/><path d="M16 21V5a2 2 0 0 0-2-2h-4a2 2 0 0 0-2 2v16"/>"#,
            Icon::Bed => r#"<path d="M2 4v16M2 8h18a2 2 0 0 1 2 2v10M2 17h20M6 8v9"/>"#,
            Icon::User => r#"<circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/>"#,
            Icon::Volume => r#"<path d="M11 5 6 9H2v6h4l5 4z"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/><path d="M19 5a10 10 0 0 1 0 14"/>"#,
            Icon::VolumeLow => r#"<path d="M11 5 6 9H2v6h4l5 4z"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/>"#,
            Icon::VolumeNone => r#"<path d="M11 5 6 9H2v6h4l5 4z"/>"#,
            Icon::SunDim => r#"<circle cx="12" cy="12" r="4"/><path d="M12 4h.01M12 20h.01M4 12h.01M20 12h.01M6.3 6.3h.01M17.7 17.7h.01M6.3 17.7h.01M17.7 6.3h.01"/>"#,
            Icon::VolumeOff => r#"<path d="M11 5 6 9H2v6h4l5 4z"/><path d="m16 9 6 6"/><path d="m22 9-6 6"/>"#,
            Icon::Folder => r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#,
            Icon::Globe => r#"<circle cx="12" cy="12" r="9"/><path d="M3 12h18"/><path d="M12 3a14 14 0 0 1 0 18a14 14 0 0 1 0-18"/>"#,
            Icon::Terminal => r#"<path d="m5 7 5 5-5 5"/><path d="M12 17h7"/>"#,
            Icon::Code => r#"<path d="m8 7-5 5 5 5"/><path d="m16 7 5 5-5 5"/>"#,
            Icon::Pulse => r#"<path d="M3 12h4l3-7 4 14 3-7h4"/>"#,
            Icon::Gear => r#"<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/>"#,
            Icon::Spark => r#"<path d="M12 2.5c.7 4.8 3.9 8 8.7 8.7v1.6c-4.8.7-8 3.9-8.7 8.7c-.7-4.8-3.9-8-8.7-8.7v-1.6c4.8-.7 8-3.9 8.7-8.7z"/><circle cx="12" cy="12" r="1.2"/>"#,
            Icon::Agent => r#"<path d="M12 2.5 20.2 7.25v9.5L12 21.5l-8.2-4.75v-9.5z"/><circle cx="12" cy="12" r="2.5"/>"#,
            Icon::Ring => r#"<circle cx="12" cy="12" r="11.3" stroke-width="1.4"/>"#,
            Icon::Grid => r#"<rect x="3" y="4" width="7" height="7" rx="2"/><rect x="14" y="4" width="7" height="7" rx="2"/><rect x="3" y="14" width="7" height="7" rx="2"/><rect x="14" y="14" width="7" height="7" rx="2"/>"#,
            Icon::Min => r#"<path d="M6 12h12"/>"#,
            Icon::Max => r#"<rect x="5" y="5" width="14" height="14" rx="3"/>"#,
            Icon::Close => r#"<path d="M6 6l12 12M18 6 6 18"/>"#,
            Icon::ChevronDown => r#"<path d="m6 9 6 6 6-6"/>"#,
            Icon::ChevronUp => r#"<path d="m6 15 6-6 6 6"/>"#,
            Icon::ChevronRight => r#"<path d="m9 6 6 6-6 6"/>"#,
            Icon::Check => r#"<path d="m5 12.5 4.5 4.5L19 7.5"/>"#,
            Icon::Keyboard => r#"<rect x="2.5" y="6" width="19" height="12" rx="2.5"/><path d="M6.5 10h.01M10 10h.01M13.5 10h.01M17 10h.01M7 14h10"/>"#,
            Icon::Palette => r#"<path d="M12 2.5a9.5 9.5 0 0 0 0 19c1 0 1.6-.8 1.6-1.6 0-.5-.2-.8-.4-1.1-.3-.3-.4-.6-.4-1.1a1.6 1.6 0 0 1 1.6-1.6h1.9a5.3 5.3 0 0 0 5.3-5.3C21.6 6.3 17.3 2.5 12 2.5z"/><circle cx="13.5" cy="7" r=".6"/><circle cx="17.3" cy="10.6" r=".6"/><circle cx="8.6" cy="7.9" r=".6"/><circle cx="6.8" cy="12.6" r=".6"/>"#,
            Icon::Image => r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><circle cx="9" cy="9.5" r="1.6"/><path d="m21 15.5-4.6-4.6a1.5 1.5 0 0 0-2.1 0L5 20"/>"#,
            Icon::Sun => r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>"#,
            Icon::Moon => r#"<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9z"/>"#,
            Icon::Focus => r#"<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="3"/>"#,
            Icon::Home => r#"<path d="M4 11 12 4l8 7"/><path d="M6 10v9h12v-9"/>"#,
            Icon::Clock => r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#,
            Icon::Server => r#"<rect x="4" y="4" width="16" height="7" rx="2"/><rect x="4" y="13" width="16" height="7" rx="2"/><path d="M8 7.5h.01M8 16.5h.01"/>"#,
            Icon::Trash => r#"<path d="M4 7h16"/><path d="M9 7V4h6v3"/><path d="M6 7l1 13h10l1-13"/>"#,
            Icon::ChevLeft => r#"<path d="m15 6-6 6 6 6"/>"#,
            Icon::ChevRight => r#"<path d="m9 6 6 6-6 6"/>"#,
            Icon::List => r#"<path d="M8 6h12M8 12h12M8 18h12"/><path d="M4 6h.01M4 12h.01M4 18h.01"/>"#,
            Icon::Columns => r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16M15 4v16"/>"#,
            Icon::Split => r#"<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M12 4v16"/><path d="m7 10-2 2 2 2M17 10l2 2-2 2"/>"#,
            Icon::Search => r#"<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/>"#,
            Icon::Eye => r#"<path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>"#,
            Icon::Edit => r#"<path d="M4 20h4L19 9l-4-4L4 16z"/>"#,
            Icon::Copy => r#"<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h3"/>"#,
            Icon::Plus => r#"<path d="M12 5v14M5 12h14"/>"#,
            Icon::Monitor => r#"<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/>"#,
            Icon::Smartphone => r#"<rect width="14" height="20" x="5" y="2" rx="2" ry="2"/><path d="M12 18h.01"/>"#,
            Icon::Gamepad => r#"<path d="M7.5 7h9a5 5 0 0 1 4.9 6l-.8 3.6a2.4 2.4 0 0 1-4.2 1L14.5 15h-5l-1.9 2.6a2.4 2.4 0 0 1-4.2-1L2.6 13a5 5 0 0 1 4.9-6z"/><path d="M8 9.5v4M6 11.5h4"/><path d="M15.5 10.5h.01M17.5 12.5h.01"/>"#,
            Icon::Dock => r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M8 16.5h8"/>"#,
            Icon::TopBar => r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M14 7.5h4"/>"#,
            Icon::File => r#"<path d="M7 3h7l5 5v13H7z"/><path d="M14 3v5h5"/>"#,
            Icon::Download => r#"<path d="M12 4v12"/><path d="m7 11 5 5 5-5"/><path d="M5 20h14"/>"#,
            Icon::Music => r#"<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>"#,
            Icon::Film => r#"<rect x="3" y="3" width="18" height="18" rx="2.5"/><path d="M7.5 3v18M16.5 3v18M3 12h18M3 7.5h4.5M3 16.5h4.5M16.5 7.5H21M16.5 16.5H21"/>"#,
            Icon::Users => r#"<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M22 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/>"#,
            Icon::Worktree => r#"<circle cx="6" cy="5" r="2"/><circle cx="6" cy="19" r="2"/><circle cx="18" cy="7" r="2"/><path d="M6 7v10"/><path d="M18 9c0 5-12 3-12 8"/>"#,
            Icon::Template => r#"<rect x="3" y="3" width="18" height="7" rx="1.5"/><rect x="3" y="14" width="9" height="7" rx="1.5"/><rect x="16" y="14" width="5" height="7" rx="1.5"/>"#,
            Icon::Power => r#"<path d="M12 3v8"/><path d="M17.7 6.8a8 8 0 1 1-11.4 0"/>"#,
            Icon::Plug => r#"<path d="M9 2v5M15 2v5"/><path d="M6 7h12v4a6 6 0 0 1-12 0z"/><path d="M12 17v5"/>"#,
            Icon::Restart => r#"<path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/>"#,
            Icon::Lock => r#"<rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/>"#,
            Icon::LogOut => r#"<path d="M10 20H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h4"/><path d="m15 16 4-4-4-4"/><path d="M19 12H9"/>"#,
            Icon::ShotScreen => r#"<path d="M3 8V6a3 3 0 0 1 3-3h2M16 3h2a3 3 0 0 1 3 3v2M21 16v2a3 3 0 0 1-3 3h-2M8 21H6a3 3 0 0 1-3-3v-2"/><rect x="7" y="7.5" width="10" height="9" rx="1.5"/>"#,
            Icon::ShotWindow => r#"<rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="M3 9.5h18"/><path d="M6 7.2h.01M8.5 7.2h.01"/>"#,
            Icon::ShotArea => r#"<path d="M4 8V6a2 2 0 0 1 2-2h2M11 4h2M16 4h2a2 2 0 0 1 2 2v2M20 11v2M20 16v2a2 2 0 0 1-2 2h-2M13 20h-2M8 20H6a2 2 0 0 1-2-2v-2M4 13v-2"/>"#,
            Icon::Pointer => r#"<path d="M6 3.5v14.2l3.7-3.4 2.6 5.9 2.4-1.1-2.6-5.8h5.2z"/>"#,
            Icon::Timer => r#"<circle cx="12" cy="13.5" r="7.5"/><path d="M12 9.5v4l2.5 2"/><path d="M9.5 2.5h5M12 2.5V6"/>"#,
            Icon::MarkArrow => r#"<path d="M5 19 18 6"/><path d="M9.5 5.5H18.5V14.5"/>"#,
            Icon::MarkOval => r#"<ellipse cx="12" cy="12" rx="9" ry="6.5"/>"#,
            Icon::MarkBox => r#"<rect x="4" y="6" width="16" height="12" rx="1.5"/>"#,
            Icon::MarkLine => r#"<path d="M5 19 19 5"/>"#,
            Icon::MarkPen => r#"<path d="m8.5 15.5 8-8a2.1 2.1 0 0 1 3 3l-8 8H8.5z"/><path d="M4 20.5h6"/>"#,
            Icon::MarkText => r#"<path d="M5.5 6.5V5h13v1.5M12 5v14M9.5 19h5"/>"#,
            Icon::MarkStep => r#"<circle cx="12" cy="12" r="8.5"/><path d="M10.6 9.6 12.6 8.2V16"/>"#,
            // A drop, as blur tools draw it: the old grid read as a table.
            Icon::MarkBlur => r#"<path d="M12 3.2c3.3 3.9 6.2 7.2 6.2 10.9a6.2 6.2 0 0 1-12.4 0c0-3.7 2.9-7 6.2-10.9z"/><path d="M9.1 14.5a3 3 0 0 0 2.6 2.7"/>"#,
            Icon::MarkSpot => r#"<path d="M5.5 3.5h13a2 2 0 0 1 2 2v13a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2v-13a2 2 0 0 1 2-2zM9.5 8.5a1 1 0 0 0-1 1v5a1 1 0 0 0 1 1h5a1 1 0 0 0 1-1v-5a1 1 0 0 0-1-1z" fill="currentColor" fill-opacity=".35" fill-rule="evenodd" stroke="none"/><rect x="3.5" y="3.5" width="17" height="17" rx="2"/><rect x="8.5" y="8.5" width="7" height="7" rx="1"/>"#,
            Icon::MarkCrop => r#"<path d="M6.5 2.5v13a2 2 0 0 0 2 2h13"/><path d="M17.5 21.5v-13a2 2 0 0 0-2-2h-13"/>"#,
            Icon::Undo => r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/>"#,
            Icon::Redo => r#"<path d="m15 14 5-5-5-5"/><path d="M20 9H9.5a5.5 5.5 0 0 0 0 11H13"/>"#,
            Icon::Markup => r#"<rect x="3" y="4.5" width="14" height="12" rx="2"/><path d="m3.5 14 3.6-3.6 2.6 2.6 1.8-1.8 2.2 2.2"/><path d="m13.2 20.3.5-2.8 6-6a1.6 1.6 0 0 1 2.3 2.3l-6 6z"/>"#,
            Icon::Hdd => r#"<path d="M22 12H2"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/><path d="M6 16h.01M10 16h.01"/>"#,
            Icon::Nvme => r#"<rect x="2" y="8" width="20" height="8" rx="1.5"/><path d="M6 12h5M14 11h3v2h-3zM20 10.5v3"/>"#,
            Icon::Ssd => r#"<rect x="5" y="3" width="14" height="18" rx="2"/><path d="M9 7h6M9 17h.01"/>"#,
            Icon::Usb => r#"<circle cx="10" cy="7" r="1"/><circle cx="4" cy="20" r="1"/><path d="M4.7 19.3 19 5M21 3l-3 1 2 2zM9.26 7.68 5 12l2 5M10 14l5 2 3.5-3.5M18 12l1-1 1 1-1 1z"/>"#,
            Icon::More => r#"<circle cx="5" cy="12" r="1.3"/><circle cx="12" cy="12" r="1.3"/><circle cx="19" cy="12" r="1.3"/>"#,
            Icon::Shield => r#"<path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/>"#,
            Icon::Alert => r#"<path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z"/><path d="M12 9v4M12 17h.01"/>"#,
            Icon::Eject => r#"<path d="M5 17h14"/><path d="M12 5l7 8H5z"/>"#,
            Icon::Play => r#"<path d="m7 4 12 8-12 8z"/>"#,
            Icon::Pause => r#"<rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/>"#,
            Icon::Next => r#"<path d="m5 4 10 8-10 8z"/><path d="M19 5v14"/>"#,
            Icon::Previous => r#"<path d="m19 20-10-8 10-8z"/><path d="M5 19V5"/>"#,
            Icon::Wrench => r#"<path d="M14.7 6.3a4 4 0 0 0-5.4 5.4L3 18l3 3 6.3-6.3a4 4 0 0 0 5.4-5.4l-2.5 2.5-2.4-.6-.6-2.4z"/>"#,
            Icon::Eraser => r#"<path d="m7 21-4.3-4.3a1 1 0 0 1 0-1.4l10-10a1 1 0 0 1 1.4 0l5.6 5.6a1 1 0 0 1 0 1.4L11 21z"/><path d="M22 21H7M5 11l9 9"/>"#,
            Icon::Resize => r#"<path d="M21 3 14 10M21 3h-6M21 3v6M3 21l7-7M3 21h6M3 21v-6"/>"#,
            Icon::Gauge => r#"<path d="m12 14 4-4"/><path d="M3.34 19a10 10 0 1 1 17.32 0"/>"#,
            Icon::Table => r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 10h18M9 10v10"/>"#,
            Icon::Restore => r#"<path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><path d="M3 3v5h5"/>"#,
            Icon::Paperclip => r#"<path d="m21.4 11.1-9.2 9.2a6 6 0 0 1-8.5-8.5l8.6-8.6a4 4 0 0 1 5.7 5.7l-8.6 8.5a2 2 0 0 1-2.8-2.8l8.5-8.5"/>"#,
            Icon::Tag => concat!(
                r#"<path d="M12.6 2.6A2 2 0 0 0 11.2 2H4a2 2 0 0 0-2 2v7.2a2 2 0 0 0 .6 1.4l8.7 8.7a2.4 2.4 0 0 0 3.4 0l6.6-6.6a2.4 2.4 0 0 0 0-3.4z""#,
                r#" stroke-linejoin="round"/><circle cx="7.5" cy="7.5" r="1"/>"#
            ),
            Icon::Stop => r#"<rect x="6.5" y="6.5" width="11" height="11" rx="2"/>"#,
            Icon::MicOff => concat!(
                r#"<rect x="9" y="2.5" width="6" height="12" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0"/>"#,
                r#"<path d="M12 17.5V21M9 21h6"/><path d="M3.5 3.5l17 17"/>"#
            ),
            Icon::Mic => r#"<rect x="9" y="2.5" width="6" height="12" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0"/><path d="M12 17.5V21M9 21h6"/>"#,
            Icon::Key => r#"<circle cx="7.5" cy="15.5" r="4.5"/><path d="m10.7 12.3 9.3-9.3"/><path d="m16.5 6.5 3 3M14 9l2 2"/>"#,
            Icon::MediaPlay => r#"<path d="M7 4.9v14.2a1.2 1.2 0 0 0 1.8 1l11.3-7.1a1.2 1.2 0 0 0 0-2L8.8 3.9A1.2 1.2 0 0 0 7 4.9z" fill="currentColor" stroke="none"/>"#,
            Icon::MediaPause => r#"<rect x="5.5" y="4" width="4.5" height="16" rx="1.4" fill="currentColor" stroke="none"/><rect x="14" y="4" width="4.5" height="16" rx="1.4" fill="currentColor" stroke="none"/>"#,
            Icon::MediaPrev => r#"<path d="M12 7.3v9.4a1 1 0 0 1-1.6.8L4 12.8a1 1 0 0 1 0-1.6l6.4-4.7a1 1 0 0 1 1.6.8zM21 7.3v9.4a1 1 0 0 1-1.6.8L13 12.8a1 1 0 0 1 0-1.6l6.4-4.7a1 1 0 0 1 1.6.8z" fill="currentColor" stroke="none"/>"#,
            Icon::MediaNext => r#"<path d="M12 7.3v9.4a1 1 0 0 0 1.6.8l6.4-4.7a1 1 0 0 0 0-1.6l-6.4-4.7a1 1 0 0 0-1.6.8zM3 7.3v9.4a1 1 0 0 0 1.6.8L11 12.8a1 1 0 0 0 0-1.6L4.6 6.5A1 1 0 0 0 3 7.3z" fill="currentColor" stroke="none"/>"#,
            Icon::ThumbUp => r#"<path d="M7 10v12"/><path d="M15 5.88 14 10h5.83a2 2 0 0 1 1.92 2.56l-2.33 8A2 2 0 0 1 17.5 22H4a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2h2.76a2 2 0 0 0 1.79-1.11L12 2a3.13 3.13 0 0 1 3 3.88Z"/>"#,
            Icon::ThumbDown => r#"<path d="M17 14V2"/><path d="M9 18.12 10 14H4.17a2 2 0 0 1-1.92-2.56l2.33-8A2 2 0 0 1 6.5 2H20a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-2.76a2 2 0 0 0-1.79 1.11L12 22a3.13 3.13 0 0 1-3-3.88Z"/>"#,
            Icon::Star => r#"<path d="M12 3.2l2.6 5.4 5.9.9-4.3 4.1 1 5.9L12 16.7l-5.3 2.8 1-5.9-4.3-4.1 5.9-.9z" stroke-linejoin="round"/>"#,
            Icon::StarOn => concat!(
                r#"<path d="M12 3.2l2.6 5.4 5.9.9-4.3 4.1 1 5.9L12 16.7l-5.3 2.8 1-5.9-4.3-4.1 5.9-.9z""#,
                r#" stroke-linejoin="round" fill="currentColor"/>"#
            ),
            Icon::ThumbUpOn => r#"<path d="M7 10v12"/><path d="M15 5.88 14 10h5.83a2 2 0 0 1 1.92 2.56l-2.33 8A2 2 0 0 1 17.5 22H4a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2h2.76a2 2 0 0 0 1.79-1.11L12 2a3.13 3.13 0 0 1 3 3.88Z" fill="currentColor"/>"#,
            Icon::ThumbDownOn => r#"<path d="M17 14V2"/><path d="M9 18.12 10 14H4.17a2 2 0 0 1-1.92-2.56l2.33-8A2 2 0 0 1 6.5 2H20a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-2.76a2 2 0 0 0-1.79 1.11L12 22a3.13 3.13 0 0 1-3-3.88Z" fill="currentColor"/>"#,
            Icon::Cpu => concat!(
                r#"<rect width="16" height="16" x="4" y="4" rx="2"/>"#,
                r#"<rect width="6" height="6" x="9" y="9" rx="1"/><path d="M15 2v2M15 20v2M2 15h2M2 9h2M20 15h2M20 9h2M9 2v2M9 20v2"/>"#
            ),
            Icon::Thermo => r#"<path d="M14 4v10.54a4 4 0 1 1-4 0V4a2 2 0 0 1 4 0Z"/>"#,
            Icon::Fan => concat!(
                r#"<path d="M10.83 16.38a6.08 6.08 0 0 1-8.62-7l5.41 1.45a6.08 6.08 0 0 1 7-8.62l-1.45 5.41"#,
                r#"a6.08 6.08 0 0 1 8.62 7l-5.41-1.45a6.08 6.08 0 0 1-7 8.62l1.45-5.41Z"/>"#,
                r#"<path d="M12 12v.01"/>"#
            ),
            Icon::Bolt => concat!(
                r#"<path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13"#,
                r#" 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z"/>"#
            ),
            Icon::Ram => concat!(
                r#"<path d="M6 19v-3M10 19v-3M14 19v-3M18 19v-3M8 11V9M16 11V9M12 11V9M2 15h20"/>"#,
                r#"<path d="M2 7a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v1.1a2 2 0 0 0 0 3.84V17"#,
                r#"a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-5.06a2 2 0 0 0 0-3.84Z"/>"#
            ),
            Icon::Cloud => r#"<path d="M17.5 19H9a7 7 0 1 1 6.71-9h1.79a4.5 4.5 0 1 1 0 9Z"/>"#,
            Icon::ThemeSystem | Icon::ThemeLight | Icon::ThemeDark | Icon::FolderArt(_) | Icon::FileArt(_) => "",
            Icon::Arc(_) | Icon::Sweep(_) | Icon::Battery(_) | Icon::Branch(_) => "",
        }
    }
}

/// A tree's branch drawn for a 30 px row (a grid unit is 30/24 px, so 0.8
/// unit is 1 px): the thread 2 px in from the left, a bend of 6 px radius
/// into the twig at the row's middle, the twig ending 12 px in. `last`: the
/// thread stops at the bend, else it runs on to the row's bottom.
pub(super) fn branch(last: bool) -> String {
    let down = if last { "" } else { "M1.6 7.2V24" };
    format!(r#"<path d="M1.6 0V7.2A4.8 4.8 0 0 0 6.4 12H9.6{down}" stroke-width="0.8" stroke-linecap="butt"/>"#)
}

/// The kit's `.batt`, drawn in a 28 px box (a grid unit is 28/24 px): a 22 × 11
/// body ringed 1.2 px outside, a bar 2 px in and 7 px high as long as
/// `22 × level − 3` px, and a 2 × 4 nub 4 px past the body.
pub(super) fn battery(level: u8) -> String {
    const U: f32 = 28.0 / 24.0;
    let bar = (22.0 * f32::from(level.min(100)) / 100.0 - 3.0).max(0.0) / U;
    let fill = if bar > 0.0 {
        format!(r#"<rect x="2.74" y="9" width="{bar:.2}" height="6" rx="1.29" fill="currentColor" stroke="none"/>"#)
    } else {
        String::new()
    };
    format!(
        concat!(
            r#"<rect x="0.51" y="6.77" width="19.89" height="10.46" rx="3.51" stroke-width="1.03" stroke-opacity="0.85"/>"#,
            r#"<rect x="21.6" y="10.29" width="1.71" height="3.43" rx="0.4" fill="currentColor" stroke="none"/>{fill}"#
        ),
        fill = fill
    )
}

/// The ring of [`Icon::Ring`] from the top, clockwise, `deg` degrees long.
pub(super) fn sweep(deg: u16) -> String {
    const R: f32 = 11.3;
    match deg {
        0 => String::new(),
        360.. => format!(r#"<circle cx="12" cy="12" r="{R}" stroke-width="1.4"/>"#),
        _ => {
            let a = (deg as f32).to_radians();
            let (x, y) = (12.0 + R * a.sin(), 12.0 - R * a.cos());
            format!(r#"<path d="M12 {top}A{R} {R} 0 {large} 1 {x:.3} {y:.3}" stroke-width="1.4"/>"#, top = 12.0 - R, large = u8::from(deg > 180))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sweep_runs_clockwise_from_the_top() {
        assert_eq!(sweep(0), "");
        assert!(sweep(360).starts_with("<circle"), "a whole turn is the ring");
        assert!(sweep(90).contains("0 0 1 23.300 12.000"), "a quarter ends at the right: {}", sweep(90));
        assert!(sweep(270).contains(" 0 1 1 "), "past half a turn: the large arc");
    }

    /// The agents' glyph is NovaOS's own, a hexagon with a dot: not the burst
    /// of rays it was, which read as Anthropic's mark for Claude.
    #[test]
    fn the_agents_glyph_is_no_burst_of_rays() {
        let svg = Icon::Agent.paths();
        assert!(svg.contains("<circle cx=\"12\" cy=\"12\" r=\"2.5\"/>") && svg.contains("M12 2.5 20.2 7.25"), "{svg}");
        assert!(!svg.contains("M12 9V2.5M15 12h6.5"), "the rays are gone: {svg}");
    }
}
