// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Archives: compressing items into one zip ("Сжать") and extracting zips
//! and tarballs ("Извлечь всё"). The work goes into a hidden temporary
//! name inside the target folder and is renamed into place at the end, so
//! a cancel or an error leaves nothing behind. An archive holding one item
//! extracts as that item, without a needless folder around it.
//!
//! Parts: the zip format written (`zip`) and read (`unzip`), walking the
//! chosen items into a zip (`pack`), tarballs through `tar` (`tar`). This
//! file holds names, the temporary place, and the last look at what was
//! extracted.

mod pack;
mod tar;
mod unzip;
mod zip;

use super::remove::remove_tree_forced;
use super::*;
use std::io::BufWriter;

/// Extensions `extract` understands, longest first among those sharing an end.
const TAR_EXTS: [&str; 11] = [".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tbz", ".tar.zst", ".tzst", ".tar.lz", ".tar"];

#[derive(Debug, PartialEq)]
enum Format {
    Zip,
    Tar,
}

/// The format of an archive named `name`, and its extension's length in bytes.
fn format_of(name: &str) -> Option<(Format, usize)> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".zip") {
        return Some((Format::Zip, 4));
    }
    TAR_EXTS.iter().find(|e| lower.ends_with(*e)).map(|e| (Format::Tar, e.len()))
}

/// `name` is an archive [`extract`] can open.
pub fn is_archive(name: &str) -> bool {
    format_of(name).is_some()
}

/// The name of what an archive extracts to: "фото.zip" → "фото",
/// "src.tar.gz" → "src"; "Архив" when nothing is left.
fn base_name(name: &str) -> String {
    let stem = format_of(name).map_or(name, |(_, n)| &name[..name.len() - n]);
    if stem.is_empty() { "Архив".to_owned() } else { stem.to_owned() }
}

/// The zip's name for `paths`: "отчёт.pdf" → "отчёт.zip", a folder "фото"
/// → "фото.zip", several items → "Архив.zip".
fn zip_name(paths: &[PathBuf]) -> OsString {
    let one = match paths {
        [one] => one,
        _ => return OsString::from("Архив.zip"),
    };
    let Some(name) = one.file_name() else { return OsString::from("Архив.zip") };
    let bytes = name.as_bytes();
    let folder = fs::symlink_metadata(one).is_ok_and(|m| m.is_dir());
    let stem = match bytes.iter().rposition(|&b| b == b'.') {
        Some(i) if i > 0 && !folder => &bytes[..i],
        _ => bytes,
    };
    with_tail(OsStr::from_bytes(stem), ".zip", NAME_MAX, false)
}

/// A hidden temporary file or folder in the target folder, removed when
/// dropped unless it was placed.
struct Temp {
    path: PathBuf,
    placed: bool,
}

impl Temp {
    /// Make one with `make` at a fresh hidden name in `dir`.
    fn new<T>(dir: &Path, mut make: impl FnMut(&Path) -> io::Result<T>) -> io::Result<(Self, T)> {
        use std::sync::atomic::AtomicU32;
        static NEXT: AtomicU32 = AtomicU32::new(0);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!(".nova-archive-{}-{n}.part", std::process::id()));
            match make(&path) {
                Ok(v) => return Ok((Self { path, placed: false }, v)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// Rename it into `dir` at a free name for `name`.
    fn place(&mut self, dir: &Path, name: &OsStr) -> io::Result<PathBuf> {
        let target = place_at_free_name(&self.path, dir, name)?;
        self.placed = true;
        Ok(target)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if !self.placed {
            let _ = remove_tree_forced(&self.path);
        }
    }
}

/// Rename `from` into `dir` at a free name for `name`, never over anything.
/// A read-only folder moving to another folder must be writable for the
/// moment (its ".." changes): it gets its owner's write bit and back.
fn place_at_free_name(from: &Path, dir: &Path, name: &OsStr) -> io::Result<PathBuf> {
    let meta = fs::symlink_metadata(from)?;
    let mode = meta.permissions().mode();
    let shut = meta.is_dir() && mode & 0o200 == 0;
    if shut {
        fs::set_permissions(from, fs::Permissions::from_mode(mode | 0o200))?;
    }
    let placed = at_free_name(dir, name, !meta.is_dir(), |t| match rename_noreplace(from, t) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    });
    if shut {
        let at = placed.as_deref().unwrap_or(from);
        let _ = fs::set_permissions(at, fs::Permissions::from_mode(mode));
    }
    placed
}

/// Compress `paths` into one zip in `dest_dir` ("NAME.zip" for one item,
/// "Архив.zip" for several, at a free name). What may not be read is
/// named in `failed` and left out; pipes and devices are skipped. `done`
/// is the zip, `sources` the first item.
pub fn compress(paths: &[PathBuf], dest_dir: &Path, p: &Progress) -> Report {
    let Some(first) = paths.first() else { return Report::fail(dest_dir, invalid("нечего сжимать")) };
    let mut report = Report::default();
    let made = Temp::new(dest_dir, |t| fs::OpenOptions::new().write(true).create_new(true).mode(0o666).open(t));
    let result = made.and_then(|(mut tmp, file)| {
        let meta = file.metadata()?;
        let mut zip = zip::ZipWriter::new(BufWriter::with_capacity(256 << 10, file));
        pack::pack(paths, &mut zip, (meta.dev(), meta.ino()), p, &mut report)?;
        if zip.len() == 0 {
            return Ok(None);
        }
        zip.finish()?.into_inner().map_err(|e| e.into_error())?;
        tmp.place(dest_dir, &zip_name(paths)).map(Some)
    });
    match result {
        Ok(Some(zip)) => report.did(first, zip),
        // What could not be read is named already; else say why there is no zip.
        Ok(None) if report.failed.is_empty() => report.failed.push((first.clone(), invalid("нечего сжимать"))),
        Ok(None) => {}
        Err(_) if p.cancelled() => report.cancelled = true,
        Err(e) => report.failed.push((dest_dir.to_owned(), e)),
    }
    report
}

/// Extract `archive` (zip or a tarball, see [`is_archive`]) into
/// `dest_dir`: into a new folder named after it, or, when it holds just one
/// item at its top, as that item. Names are free ones, nothing is
/// overwritten. `done` is the folder or item made, `sources` the archive.
pub fn extract(archive: &Path, dest_dir: &Path, p: &Progress) -> Report {
    let mut report = Report::default();
    let name = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some((format, _)) = format_of(&name) else { return Report::fail(archive, invalid("незнакомый вид архива")) };
    let result = Temp::new(dest_dir, |t| fs::create_dir(t)).and_then(|(mut tmp, ())| {
        match format {
            Format::Zip => unzip::unzip(archive, &tmp.path, p, &mut report)?,
            Format::Tar => tar::untar(archive, &tmp.path, p)?,
        }
        p.check()?;
        let root = fs::canonicalize(&tmp.path)?;
        prune(&root, &root, &mut report)?;
        let mut top = fs::read_dir(&tmp.path)?.map(|e| e.map(|e| e.file_name())).collect::<io::Result<Vec<_>>>()?;
        match (top.pop(), top.is_empty()) {
            // One item: it goes in place of the folder; the emptied temporary folder goes.
            (Some(only), true) => place_at_free_name(&tmp.path.join(&only), dest_dir, &only),
            _ => tmp.place(dest_dir, OsStr::new(&base_name(&name))),
        }
    });
    match result {
        Ok(made) => report.did(archive, made),
        Err(_) if p.cancelled() => report.cancelled = true,
        Err(e) => report.failed.push((archive.to_owned(), e)),
    }
    report
}

/// The last look at an extracted tree under `root` (canonical): links
/// that are absolute, dangle or lead outside it are removed (counted as
/// skipped), and setuid and setgid bits are cleared. A folder its owner
/// may not enter or change is opened for the look and closed again.
fn prune(dir: &Path, root: &Path, report: &mut Report) -> io::Result<()> {
    let meta = fs::symlink_metadata(dir)?;
    let mode = meta.permissions().mode() & 0o7777;
    let shut = mode & 0o700 != 0o700;
    if shut {
        fs::set_permissions(dir, fs::Permissions::from_mode(mode | 0o700))?;
    }
    let result = (|| {
        for e in fs::read_dir(dir)? {
            let path = e?.path();
            let m = fs::symlink_metadata(&path)?;
            if m.file_type().is_symlink() {
                let inside = fs::read_link(&path)?.is_relative() && fs::canonicalize(&path).is_ok_and(|t| t.starts_with(root));
                if !inside {
                    fs::remove_file(&path)?;
                    report.skipped += 1;
                }
                continue;
            }
            if m.is_dir() {
                prune(&path, root, report)?;
            } else if m.permissions().mode() & 0o6000 != 0 {
                fs::set_permissions(&path, fs::Permissions::from_mode(m.permissions().mode() & 0o1777))?;
            }
        }
        Ok(())
    })();
    // Back as it was, without setuid and setgid.
    if shut || mode & 0o6000 != 0 {
        fs::set_permissions(dir, fs::Permissions::from_mode(mode & 0o1777))?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-archive-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn mode(p: &Path) -> u32 {
        fs::symlink_metadata(p).unwrap().permissions().mode() & 0o7777
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }

    fn have(program: &str) -> bool {
        Command::new(program).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
    }

    #[test]
    fn names_of_archives() {
        assert!(is_archive("фото.ZIP") && is_archive("src.tar.gz") && is_archive("a.tgz") && is_archive("b.tar.zst"));
        assert!(!is_archive("отчёт.pdf") && !is_archive("zip"));
        assert_eq!(base_name("фото.zip"), "фото");
        assert_eq!(base_name("src.TAR.GZ"), "src");
        assert_eq!(base_name("v1.2.tar.xz"), "v1.2");
        assert_eq!(base_name(".zip"), "Архив");
        let d = tmp("names");
        fs::create_dir(d.join("фото.2026")).unwrap();
        assert_eq!(zip_name(&[d.join("отчёт.pdf")]), "отчёт.zip");
        assert_eq!(zip_name(&[d.join("фото.2026")]), "фото.2026.zip", "a folder keeps its whole name");
        assert_eq!(zip_name(&[d.join("a"), d.join("b")]), "Архив.zip");
        fs::remove_dir_all(d).unwrap();
    }

    /// проект/: документы/отчёт.txt, пусто/, run.sh (executable), ссылка → документы/отчёт.txt
    fn project(d: &Path) -> PathBuf {
        let top = d.join("проект");
        fs::create_dir_all(top.join("документы")).unwrap();
        fs::create_dir_all(top.join("пусто")).unwrap();
        fs::write(top.join("документы/отчёт.txt"), "квартальный отчёт ".repeat(1000)).unwrap();
        fs::write(top.join("run.sh"), "#!/bin/sh\necho ok\n").unwrap();
        fs::set_permissions(top.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("документы/отчёт.txt", top.join("ссылка")).unwrap();
        top
    }

    #[test]
    fn a_folder_goes_into_a_zip_and_comes_back_whole() {
        let d = tmp("roundtrip");
        let top = project(&d);
        let r = compress(std::slice::from_ref(&top), &d, &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!((r.done.clone(), r.sources.clone()), (vec![d.join("проект.zip")], vec![top.clone()]));
        if have("unzip") {
            let ok = Command::new("unzip").arg("-tq").arg(&r.done[0]).stdout(Stdio::null()).status().unwrap();
            assert!(ok.success(), "Info-ZIP reads it");
        }
        let out = d.join("out");
        fs::create_dir(&out).unwrap();
        let xp = Progress::default();
        let x = extract(&r.done[0], &out, &xp);
        assert!(x.failed.is_empty(), "{:?}", x.failed);
        assert!(xp.counted() && xp.total().bytes > 18_000, "the entries' bytes are the whole");
        assert_eq!(xp.bytes(), xp.total().bytes, "and all of them were written");
        // One folder at the top: no "проект/проект".
        let back = out.join("проект");
        assert_eq!((x.done.clone(), x.sources.clone()), (vec![back.clone()], vec![r.done[0].clone()]));
        assert_eq!(names(&out), ["проект"], "no temporary leftovers");
        assert_eq!(names(&back), ["run.sh", "документы", "пусто", "ссылка"]);
        assert_eq!(fs::read(back.join("документы/отчёт.txt")).unwrap(), fs::read(top.join("документы/отчёт.txt")).unwrap());
        assert_eq!(mode(&back.join("run.sh")), 0o755);
        assert_eq!(fs::read_link(back.join("ссылка")).unwrap(), Path::new("документы/отчёт.txt"));
        assert!(back.join("пусто").is_dir());
        // Again: a free name, never over the first.
        let again = extract(&r.done[0], &out, &Progress::default());
        assert_eq!(again.done, [out.join("проект копия")]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn one_file_or_several_items() {
        let d = tmp("several");
        fs::write(d.join("отчёт.pdf"), "pdf").unwrap();
        fs::write(d.join("b.txt"), "b").unwrap();
        let one = compress(&[d.join("отчёт.pdf")], &d, &Progress::default());
        assert_eq!(one.done, [d.join("отчёт.zip")]);
        // A single file comes out as itself, at a free name.
        let x = extract(&one.done[0], &d, &Progress::default());
        assert_eq!(x.done, [d.join("отчёт копия.pdf")]);
        let both = compress(&[d.join("отчёт.pdf"), d.join("b.txt")], &d, &Progress::default());
        assert_eq!(both.done, [d.join("Архив.zip")]);
        let out = d.join("out");
        fs::create_dir(&out).unwrap();
        let x = extract(&both.done[0], &out, &Progress::default());
        assert_eq!(x.done, [out.join("Архив")]);
        assert_eq!(names(&out.join("Архив")), ["b.txt", "отчёт.pdf"]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn links_leading_out_are_dropped_and_setuid_cleared() {
        let d = tmp("prune");
        let root = d.join("root");
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join("a/f"), "f").unwrap();
        fs::set_permissions(root.join("a/f"), fs::Permissions::from_mode(0o4755)).unwrap();
        for (name, target) in [("in", "f"), ("out", "../../x"), ("abs", "/etc/passwd"), ("dangling", "nope"), ("chain", "out")] {
            std::os::unix::fs::symlink(target, root.join("a").join(name)).unwrap();
        }
        fs::write(d.join("x"), "x").unwrap();
        fs::set_permissions(root.join("a"), fs::Permissions::from_mode(0o555)).unwrap();
        let canon = fs::canonicalize(&root).unwrap();
        let mut r = Report::default();
        prune(&canon, &canon, &mut r).unwrap();
        assert_eq!(names(&root.join("a")), ["f", "in"]);
        assert_eq!(r.skipped, 4);
        assert_eq!(mode(&root.join("a/f")), 0o755);
        assert_eq!(mode(&root.join("a")), 0o555, "closed again");
        fs::set_permissions(root.join("a"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_zip_slip_leaves_nothing_behind() {
        let d = tmp("slip");
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.file(zip::Head { name: b"../x", mode: libc::S_IFREG | 0o644, mtime: None }, &mut &b"evil"[..], 4, &Progress::default()).unwrap();
        fs::write(d.join("bad.zip"), z.finish().unwrap().into_inner()).unwrap();
        let out = d.join("out");
        fs::create_dir(&out).unwrap();
        let r = extract(&d.join("bad.zip"), &out, &Progress::default());
        assert!(r.done.is_empty() && r.failed.len() == 1);
        assert!(names(&out).is_empty() && !d.join("x").exists());
        fs::remove_dir_all(d).unwrap();
    }

    /// Each link leads inside by its name, but made one after another
    /// («e» → «.», then «up» → «e/../..») they lead out: nothing under
    /// «up/» may be made through them.
    #[test]
    fn links_made_earlier_never_lead_later_entries_out() {
        let head = |name: &'static str, mode| zip::Head { name: name.as_bytes(), mode, mtime: None };
        let link = |name| head(name, libc::S_IFLNK | 0o777);
        // Links alone, then the same with a plain file under the chain, listed after the links.
        for with_file in [false, true] {
            let d = tmp(&format!("chain-{with_file}"));
            let out = d.join("out");
            fs::create_dir(&out).unwrap();
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            z.dir(head("evil/", libc::S_IFDIR | 0o755)).unwrap();
            z.file(head("evil/x.txt", libc::S_IFREG | 0o644), &mut &b"x"[..], 1, &Progress::default()).unwrap();
            z.link(link("evil/e"), b".").unwrap();
            z.link(link("evil/up"), b"e/../..").unwrap();
            z.link(link("evil/up/planted"), b"x.txt").unwrap();
            z.link(link("evil/up/made/deep"), b"x.txt").unwrap();
            if with_file {
                z.file(head("evil/up/file.txt", libc::S_IFREG | 0o644), &mut &b"f"[..], 1, &Progress::default()).unwrap();
            }
            fs::write(d.join("evil.zip"), z.finish().unwrap().into_inner()).unwrap();
            let r = extract(&d.join("evil.zip"), &out, &Progress::default());
            assert!(r.failed.is_empty(), "{:?}", r.failed);
            assert_eq!(names(&out), ["evil"], "nothing is made beside what the archive extracts to");
            assert_eq!(names(&d), ["evil.zip", "out"]);
            assert_eq!(fs::read_link(out.join("evil/e")).unwrap(), Path::new("."), "a link leading inside stays");
            if with_file {
                assert_eq!(fs::read(out.join("evil/up/file.txt")).unwrap(), b"f", "the file is made inside, in a real folder");
            }
            fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn tarballs_extract_through_tar() {
        if !have("tar") {
            return;
        }
        let d = tmp("tar");
        let src = d.join("src");
        fs::create_dir_all(src.join("каталог")).unwrap();
        fs::write(src.join("каталог/a.txt"), "a").unwrap();
        fs::write(src.join("b.txt"), "b").unwrap();
        let ok = Command::new("tar").arg("-czf").arg(d.join("пакет.tar.gz")).arg("-C").arg(&src).args(["каталог", "b.txt"]).status().unwrap();
        assert!(ok.success());
        let out = d.join("out");
        fs::create_dir(&out).unwrap();
        let r = extract(&d.join("пакет.tar.gz"), &out, &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(r.done, [out.join("пакет")]);
        assert_eq!(names(&out.join("пакет")), ["b.txt", "каталог"]);
        assert_eq!(fs::read_to_string(out.join("пакет/каталог/a.txt")).unwrap(), "a");
        // One folder at the top comes out as that folder.
        let ok = Command::new("tar").arg("-czf").arg(d.join("one.tgz")).arg("-C").arg(&src).arg("каталог").status().unwrap();
        assert!(ok.success());
        let r = extract(&d.join("one.tgz"), &out, &Progress::default());
        assert_eq!(r.done, [out.join("каталог")]);
        assert_eq!(names(&out), ["каталог", "пакет"]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn zips_of_other_programs_and_ours_read_both_ways() {
        if !have("python3") {
            return;
        }
        let d = tmp("python");
        let theirs = d.join("чужой.zip");
        let script = "import sys, zipfile\n\
            z = zipfile.ZipFile(sys.argv[1], 'w', zipfile.ZIP_DEFLATED)\n\
            z.writestr('пакет/', '')\n\
            z.writestr('пакет/данные.txt', 'данные ' * 500)\n\
            i = zipfile.ZipInfo('пакет/run.sh'); i.external_attr = (0o100755 << 16); i.create_system = 3\n\
            z.writestr(i, '#!/bin/sh\\n', zipfile.ZIP_STORED)\n\
            z.close()\n";
        assert!(Command::new("python3").args(["-I", "-c", script]).arg(&theirs).status().unwrap().success());
        let r = extract(&theirs, &d, &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(r.done, [d.join("пакет")]);
        assert_eq!(fs::read_to_string(d.join("пакет/данные.txt")).unwrap(), "данные ".repeat(500));
        assert_eq!(mode(&d.join("пакет/run.sh")), 0o755);

        let ours = compress(&[d.join("пакет")], &d, &Progress::default()).done[0].clone();
        let check = "import sys, zipfile\n\
            z = zipfile.ZipFile(sys.argv[1])\n\
            assert z.testzip() is None\n\
            print(sorted(z.namelist()))\n\
            print(oct(z.getinfo('пакет/run.sh').external_attr >> 16))\n";
        let out = Command::new("python3").args(["-I", "-c", check]).arg(&ours).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(text, "['пакет/', 'пакет/run.sh', 'пакет/данные.txt']\n0o100755\n");
        fs::remove_dir_all(d).unwrap();
    }

    /// Over 4 GiB: ZIP64 sizes and offsets. Slow and big: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn zips_over_4_gib_use_zip64() {
        let d = tmp("zip64");
        let big = d.join("big.img");
        let f = fs::File::create(&big).unwrap();
        f.set_len(4_400_000_000).unwrap();
        fs::write(d.join("after.txt"), "after").unwrap();
        let r = compress(&[big.clone(), d.join("after.txt")], &d, &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        let zip = r.done[0].clone();
        if have("unzip") {
            let out = Command::new("unzip").arg("-l").arg(&zip).output().unwrap();
            assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("4400000000"), "{}", String::from_utf8_lossy(&out.stdout));
        }
        if have("python3") {
            let check = "import sys, zipfile\nz = zipfile.ZipFile(sys.argv[1])\nassert z.testzip() is None\nassert z.read('after.txt') == b'after'\n";
            assert!(Command::new("python3").args(["-I", "-c", check]).arg(&zip).status().unwrap().success());
        }
        let mut file = std::io::BufReader::new(fs::File::open(&zip).unwrap());
        let len = fs::metadata(&zip).unwrap().len();
        let entries = unzip::directory(&mut file, len).unwrap();
        assert_eq!(entries.len(), 2);
        let mut sink = std::io::sink();
        for e in &entries {
            unzip::read_entry(&mut file, len, e, &mut sink, &Progress::default()).unwrap();
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_cancelled_compress_leaves_nothing_behind() {
        let d = tmp("cancel");
        let top = project(&d);
        let out = d.join("out");
        fs::create_dir(&out).unwrap();
        let p = Progress::default();
        p.cancel();
        let r = compress(&[top], &out, &p);
        assert!(r.cancelled && r.done.is_empty() && r.failed.is_empty());
        assert!(names(&out).is_empty());
        fs::remove_dir_all(d).unwrap();
    }
}

