// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Apply the window's edits to the latest version of the shared GTK bookmarks.
use super::Pins;
use std::{fs, io::{self, Write}, path::{Path, PathBuf}, process::{Command, Stdio}, sync::Mutex};

pub trait PinStore: Send + Sync {
    fn load(&self) -> io::Result<(String, String)>;
    fn update(&self, edit: &dyn Fn(&mut Pins)) -> io::Result<Pins>;
}

pub struct Keeper {
    store: Box<dyn PinStore>,
    // Highest saved request and edit revision. Late workers never undo a newer save.
    saved: Mutex<(u64, u64)>,
}

impl Keeper {
    pub fn new(store: impl PinStore + 'static) -> Self {
        Self { store: Box::new(store), saved: Mutex::default() }
    }

    pub fn load(&self) -> Pins {
        match self.store.load() {
            Ok((bookmarks, hidden)) => Pins::parse(&bookmarks, &hidden, Path::is_dir),
            Err(err) => {
                tracing::warn!(%err, "cannot read the sidebar's bookmarks");
                Pins::default()
            }
        }
    }

    pub fn save(&self, gen: u64, pins: &Pins) -> io::Result<Option<Pins>> {
        let mut saved = self.saved.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if gen <= saved.0 { return Ok(None); }
        let merged = self.store.update(&|current| pins.apply_since(saved.1, current))?;
        *saved = (gen, pins.revision);
        Ok(Some(merged))
    }
}

/// GTK's bookmarks file and Files' own list of hidden standard folders.
pub struct GtkBookmarks {
    pub bookmarks: PathBuf,
    pub hidden: PathBuf,
}

impl GtkBookmarks {
    /// The files of the user whose home is `home`: this user's
    /// `~/.config/gtk-3.0/bookmarks` and `~/.local/state/nova-files/sidebar-hidden`
    /// (where `XDG_CONFIG_HOME` and `XDG_STATE_HOME` say); for another home
    /// (a test's) the same names in it.
    pub fn of_home(home: &Path) -> Self {
        let (config, state) = if home == nova_paths::xdg::home() {
            (nova_paths::xdg::config_home(), nova_paths::xdg::state_home())
        } else {
            (home.join(".config"), home.join(".local/state"))
        };
        Self { bookmarks: config.join("gtk-3.0").join("bookmarks"), hidden: state.join("nova-files").join("sidebar-hidden") }
    }
}

impl PinStore for GtkBookmarks {
    fn load(&self) -> io::Result<(String, String)> {
        Ok((read_or_empty(&self.bookmarks)?, read_or_empty(&self.hidden)?))
    }

    fn update(&self, edit: &dyn Fn(&mut Pins)) -> io::Result<Pins> {
        // Files windows cooperate on both files. GTK uses its own version tag for bookmarks.
        let lock = self.hidden.with_extension("lock");
        if let Some(parent) = lock.parent() { fs::create_dir_all(parent)?; }
        let guard = fs::File::options().create(true).truncate(false).write(true).open(lock)?;
        guard.lock()?;
        for _ in 0..4 {
            let version = etag(&self.bookmarks)?;
            let (bookmarks, hidden) = self.load()?;
            let mut current = Pins::parse(&bookmarks, &hidden, Path::is_dir);
            let previous = current.bookmarks();
            edit(&mut current);
            let next = current.bookmarks();
            if previous != next {
                if let Err(err) = replace(&self.bookmarks, version.as_deref(), &next) {
                    // The shared file changed between the read and replace. Replay on that version.
                    if etag(&self.bookmarks)? != version { continue; }
                    return Err(err);
                }
            }
            let next_hidden = current.hidden_text();
            if hidden != next_hidden { nova_paths::file::write_atomic(&self.hidden, next_hidden.as_bytes())?; }
            return Ok(current);
        }
        Err(io::Error::new(io::ErrorKind::WouldBlock, "файл закладок одновременно меняет другая программа"))
    }
}

/// GIO's local backend supplies and validates this opaque tag, including changes by GTK choosers.
fn etag(path: &Path) -> io::Result<Option<String>> {
    if !path.try_exists()? { return Ok(None); }
    let info = Command::new("gio").args(["info", "-a", "etag::value", "--"]).arg(path).output()?;
    if !info.status.success() {
        if !path.try_exists()? { return Ok(None); }
        return Err(io::Error::other(String::from_utf8_lossy(&info.stderr).trim().to_owned()));
    }
    let output = String::from_utf8_lossy(&info.stdout);
    output.lines().find_map(|line| line.trim().strip_prefix("etag::value: ").map(str::to_owned))
        .map(Some).ok_or_else(|| io::Error::other("не удалось узнать версию файла закладок"))
}

fn replace(path: &Path, version: Option<&str>, text: &str) -> io::Result<()> {
    let Some(tag) = version else { return nova_paths::file::write_new(path, text.as_bytes()); };
    let mut child = Command::new("gio").args(["save", "--etag", tag, "--"]).arg(path)
        .stdin(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let written = child.stdin.take().expect("piped stdin").write_all(text.as_bytes());
    let done = child.wait_with_output()?;
    if !done.status.success() { return Err(io::Error::other(String::from_utf8_lossy(&done.stderr).trim().to_owned())); }
    written
}

fn read_or_empty(path: &Path) -> io::Result<String> {
    match std::fs::read_to_string(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_write_between_read_and_replace_wins() {
        let d = std::env::temp_dir().join(format!("nova-files-pins-tag-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let path = d.join("bookmarks");
        replace(&path, None, "file:///old\n").unwrap();
        fs::File::open(&path).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
        let old = etag(&path).unwrap().unwrap();
        nova_paths::file::write_atomic(&path, b"file:///external Archive\n").unwrap();
        assert_ne!(etag(&path).unwrap().as_ref(), Some(&old));
        assert!(replace(&path, Some(&old), "file:///stale\n").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "file:///external Archive\n");
        fs::remove_dir_all(d).unwrap();
    }
}
