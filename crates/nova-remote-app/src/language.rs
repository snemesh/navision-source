// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The language the Mac's keyboard types in, for the server's layout to
//! follow (`Input::Language`): keys go to the server as physical codes and
//! its layout makes the letters, but the Mac keeps ⌘Space, the usual switch
//! of both, to itself. Read from the Text Input Sources of Carbon
//! (`TISCopyCurrentKeyboardInputSource`), and watched by its notification of
//! a switch on the distributed notification centre. Elsewhere (a Linux
//! build) there is none: nothing is read and nothing is sent.

/// The language of a Mac input source, ISO 639-1 («ru», «en»): what its
/// identifier (`com.apple.keylayout.RussianWin`) names, else the first of
/// its languages (`kTISPropertyInputSourceLanguages`, «the language it is
/// meant for»), a region or script passed over. `None` for a source of no
/// language (Unicode Hex Input).
pub fn language(id: &str, langs: &[String]) -> Option<String> {
    let name = id.strip_prefix("com.apple.keylayout.").unwrap_or("");
    let named = [
        ("ABC", "en"),
        ("US", "en"),
        ("British", "en"),
        ("Australian", "en"),
        ("Irish", "en"),
        ("Colemak", "en"),
        ("Dvorak", "en"),
        ("Russian", "ru"),
        ("Ukrainian", "uk"),
        ("German", "de"),
        ("Austrian", "de"),
        ("French", "fr"),
    ];
    if let Some((_, lang)) = named.iter().find(|(n, _)| name.starts_with(n)) {
        return Some((*lang).to_owned());
    }
    langs.first().and_then(|l| primary(l))
}

/// The language of a language tag: «en-US» → «en», «zh-Hans» → «zh».
fn primary(tag: &str) -> Option<String> {
    let lang = tag.split(['-', '_']).next()?.to_ascii_lowercase();
    (matches!(lang.len(), 2 | 3) && lang.bytes().all(|b| b.is_ascii_lowercase())).then_some(lang)
}

#[cfg(target_os = "macos")]
pub use mac::{current, watch};

/// The language the keyboard types in now: none off a Mac.
#[cfg(not(target_os = "macos"))]
pub fn current() -> Option<String> {
    None
}

/// Off a Mac there is no switch to watch.
#[cfg(not(target_os = "macos"))]
pub fn watch(_changed: Box<dyn Fn() + Send + Sync>) {}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{c_char, c_void, CStr};
    use std::ptr;

    type CFTypeRef = *const c_void;
    type CFIndex = isize;
    type Changed = Box<dyn Fn() + Send + Sync>;
    type Callback = extern "C" fn(CFTypeRef, *mut c_void, CFTypeRef, CFTypeRef, CFTypeRef);

    const UTF8: u32 = 0x0800_0100;
    /// `CFNotificationSuspensionBehaviorDeliverImmediately`: also while the
    /// app is not the active one (the window is read again as it comes back).
    const DELIVER_IMMEDIATELY: CFIndex = 4;

    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        static kTISPropertyInputSourceID: CFTypeRef;
        static kTISPropertyInputSourceLanguages: CFTypeRef;
        static kTISNotifySelectedKeyboardInputSourceChanged: CFTypeRef;
        fn TISCopyCurrentKeyboardInputSource() -> CFTypeRef;
        fn TISGetInputSourceProperty(source: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFGetTypeID(cf: CFTypeRef) -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFArrayGetTypeID() -> usize;
        fn CFArrayGetCount(array: CFTypeRef) -> CFIndex;
        fn CFArrayGetValueAtIndex(array: CFTypeRef, index: CFIndex) -> CFTypeRef;
        fn CFStringGetCString(string: CFTypeRef, buffer: *mut c_char, size: CFIndex, encoding: u32) -> u8;
        fn CFNotificationCenterGetDistributedCenter() -> CFTypeRef;
        fn CFNotificationCenterAddObserver(
            center: CFTypeRef,
            observer: *const c_void,
            callback: Callback,
            name: CFTypeRef,
            object: CFTypeRef,
            suspension: CFIndex,
        );
    }

    /// The text of a CFString, if `cf` is one.
    ///
    /// # Safety
    /// `cf` is null or a live CoreFoundation object.
    unsafe fn string(cf: CFTypeRef) -> Option<String> {
        if cf.is_null() || CFGetTypeID(cf) != CFStringGetTypeID() {
            return None;
        }
        let mut buf = [0 as c_char; 256];
        if CFStringGetCString(cf, buf.as_mut_ptr(), buf.len() as CFIndex, UTF8) == 0 {
            return None;
        }
        CStr::from_ptr(buf.as_ptr()).to_str().ok().map(str::to_owned)
    }

    /// The texts of a CFArray of CFStrings, if `cf` is one.
    ///
    /// # Safety
    /// `cf` is null or a live CoreFoundation object.
    unsafe fn strings(cf: CFTypeRef) -> Vec<String> {
        if cf.is_null() || CFGetTypeID(cf) != CFArrayGetTypeID() {
            return Vec::new();
        }
        (0..CFArrayGetCount(cf)).map(|i| string(CFArrayGetValueAtIndex(cf, i)).unwrap_or_default()).collect()
    }

    /// The language of the keyboard's input source now ([`super::language`]).
    /// On the main thread: Text Input Sources wants it there.
    pub fn current() -> Option<String> {
        // Safety: the source is the Copy rule's (released here); its
        // properties are the Get rule's, held by the source until then.
        let (id, langs) = unsafe {
            let source = TISCopyCurrentKeyboardInputSource();
            if source.is_null() {
                return None;
            }
            let id = string(TISGetInputSourceProperty(source, kTISPropertyInputSourceID)).unwrap_or_default();
            let langs = strings(TISGetInputSourceProperty(source, kTISPropertyInputSourceLanguages));
            CFRelease(source);
            (id, langs)
        };
        let lang = super::language(&id, &langs);
        tracing::debug!(id, ?langs, ?lang, "remote: the Mac's input source");
        lang
    }

    /// `changed` on every switch of the keyboard's input source, for as long
    /// as the app runs; called on the main thread's run loop. Once.
    pub fn watch(changed: Changed) {
        // Lives as long as the app: the observer is never taken off.
        let observer = Box::into_raw(Box::new(changed));
        // Safety: the centre and the name are the system's; the observer
        // outlives every call of `heard`.
        unsafe {
            let center = CFNotificationCenterGetDistributedCenter();
            let name = kTISNotifySelectedKeyboardInputSourceChanged;
            CFNotificationCenterAddObserver(center, observer as *const c_void, heard, name, ptr::null(), DELIVER_IMMEDIATELY);
        }
    }

    extern "C" fn heard(_center: CFTypeRef, observer: *mut c_void, _name: CFTypeRef, _object: CFTypeRef, _info: CFTypeRef) {
        if observer.is_null() {
            return;
        }
        // Safety: `watch` passed its leaked `Changed` as the observer.
        let changed = unsafe { &*(observer as *const Changed) };
        changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(id: &str, langs: &[&str]) -> Option<String> {
        language(id, &langs.iter().map(|l| l.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_layout_names_its_language() {
        for (id, want) in [
            ("com.apple.keylayout.Russian", "ru"),
            ("com.apple.keylayout.RussianWin", "ru"),
            ("com.apple.keylayout.Russian-Phonetic", "ru"),
            ("com.apple.keylayout.ABC", "en"),
            ("com.apple.keylayout.ABC-QWERTZ", "en"),
            ("com.apple.keylayout.US", "en"),
            ("com.apple.keylayout.USExtended", "en"),
            ("com.apple.keylayout.British-PC", "en"),
            ("com.apple.keylayout.Ukrainian", "uk"),
            ("com.apple.keylayout.Ukrainian-PC", "uk"),
            ("com.apple.keylayout.German", "de"),
            ("com.apple.keylayout.French-PC", "fr"),
        ] {
            assert_eq!(of(id, &[]).as_deref(), Some(want), "{id}");
        }
        // The name wins over a list that starts elsewhere.
        assert_eq!(of("com.apple.keylayout.ABC", &["af", "en"]).as_deref(), Some("en"));
    }

    #[test]
    fn otherwise_the_language_it_is_meant_for() {
        assert_eq!(of("com.apple.keylayout.Polish", &["pl"]).as_deref(), Some("pl"));
        assert_eq!(of("com.apple.keylayout.Canadian-CSA", &["fr"]).as_deref(), Some("fr"), "Canadian is French here");
        assert_eq!(of("com.apple.inputmethod.SCIM.ITABC", &["zh-Hans", "zh-Hant"]).as_deref(), Some("zh"), "a script is passed over");
        assert_eq!(of("org.example.layout", &["en_GB"]).as_deref(), Some("en"), "a region too");
        assert_eq!(of("com.apple.keylayout.Polish", &[]), None, "a layout not named here, with no languages");
        assert_eq!(of("com.apple.keylayout.UnicodeHexInput", &[""]), None, "a source of no language");
        assert_eq!(of("", &["12"]), None, "not a language");
    }
}
