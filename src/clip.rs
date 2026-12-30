//! Copying and moving files for Ctrl-C, Ctrl-X and Ctrl-V.
//!
//! The clipboard holds files in the format file managers share,
//! x-special/gnome-copied-files: "copy" or "cut", then one file URI per line.
//! A paste is planned on the main thread, where each existing file it would
//! replace is put to the user, and carried out on a worker thread. Files are
//! written under a temporary name and renamed into place without replacing
//! anything, except the files the user agreed to replace. Folders are never
//! merged or replaced.

use crate::ffi::*;
use crate::thumb;
use std::ffi::CString;
use std::fs::{self, FileTimes};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The x-special/gnome-copied-files text for `paths`.
pub fn encode(cut: bool, paths: &[PathBuf]) -> String {
    let mut s = String::from(if cut { "cut" } else { "copy" });
    for p in paths {
        s.push('\n');
        s.push_str(&thumb::uri_of(p));
    }
    s
}

/// The text/uri-list text for `paths`.
pub fn uri_list(paths: &[PathBuf]) -> String {
    paths.iter().map(|p| thumb::uri_of(p) + "\r\n").collect()
}

/// Reads x-special/gnome-copied-files (`gnome`) or text/uri-list text into
/// whether the files were cut, and their paths. Only local file URIs count.
pub fn decode(bytes: &[u8], gnome: bool) -> (bool, Vec<PathBuf>) {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    let cut = gnome && lines.next() == Some("cut");
    (cut, lines.filter_map(path_of).collect())
}

fn path_of(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let b = rest.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
}

/// One file or folder to paste.
pub struct Op {
    pub src: PathBuf,
    pub dst: PathBuf,
    /// An existing file is at `dst`; the paste replaces it only once the
    /// user agrees, which sets `replace`.
    pub conflict: Option<Existing>,
    pub replace: bool,
}

/// The file at a paste's destination, and the one that would replace it.
pub struct Existing {
    pub old_size: u64,
    pub new_size: u64,
    pub old_time: Option<SystemTime>,
    pub new_time: Option<SystemTime>,
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned())
}

/// Works out what pasting `srcs` into `dir` does. Returns the operations,
/// and a message for each source that cannot be pasted.
pub fn plan(cut: bool, srcs: &[PathBuf], dir: &Path) -> (Vec<Op>, Vec<String>) {
    let (mut ops, mut errs) = (vec![], vec![]);
    let real_dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    for src in srcs {
        let name = name_of(src);
        let Some(file_name) = src.file_name() else {
            errs.push(format!("{name}: cannot paste"));
            continue;
        };
        let Ok(sm) = fs::metadata(src) else {
            errs.push(format!("{name}: no longer there"));
            continue;
        };
        let dst = dir.join(file_name);
        if let Ok(dm) = fs::metadata(&dst) {
            if dm.dev() == sm.dev() && dm.ino() == sm.ino() {
                if !cut {
                    errs.push(format!("{name} is already here"));
                }
                continue;
            }
        }
        if sm.is_dir() {
            if let Ok(real_src) = fs::canonicalize(src) {
                if real_dir.starts_with(&real_src) {
                    errs.push(format!("{name}: cannot paste a folder into itself"));
                    continue;
                }
            }
        }
        let conflict = match fs::symlink_metadata(&dst) {
            Err(_) => None,
            Ok(dm) => {
                let dm = fs::metadata(&dst).unwrap_or(dm);
                if dm.is_dir() || sm.is_dir() {
                    errs.push(format!("{name} already exists here"));
                    continue;
                }
                Some(Existing {
                    old_size: dm.len(),
                    new_size: sm.len(),
                    old_time: dm.modified().ok(),
                    new_time: sm.modified().ok(),
                })
            }
        };
        ops.push(Op { src: src.clone(), dst, conflict, replace: false });
    }
    (ops, errs)
}

/// Carries out `ops`. Returns how many succeeded and a message for each
/// failure.
pub fn execute(cut: bool, ops: &[Op]) -> (usize, Vec<String>) {
    let (mut done, mut errs) = (0, vec![]);
    for op in ops {
        let r = if cut { move_one(op) } else { copy_top(&op.src, &op.dst, op.replace) };
        match r {
            Ok(()) => {
                done += 1;
                if op.replace {
                    let uri = thumb::uri_of(&op.dst);
                    for si in 0..thumb::STORED {
                        let _ = fs::remove_file(thumb::cache_file(&uri, si));
                    }
                }
            }
            Err(e) => errs.push(format!("{}: {}", name_of(&op.src), crate::err_text(&e))),
        }
    }
    (done, errs)
}

fn move_one(op: &Op) -> io::Result<()> {
    match place(&op.src, &op.dst, op.replace) {
        Err(e) if e.raw_os_error() == Some(18) => {
            // EXDEV: another file system, so copy, then remove the source
            copy_top(&op.src, &op.dst, op.replace)?;
            if fs::symlink_metadata(&op.src)?.is_dir() {
                fs::remove_dir_all(&op.src)
            } else {
                fs::remove_file(&op.src)
            }
        }
        r => r,
    }
}

/// Renames `from` to `to`; an existing `to` is replaced only if `replace`.
pub fn place(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    if replace {
        return fs::rename(from, to);
    }
    let a = CString::new(from.as_os_str().as_bytes())?;
    let b = CString::new(to.as_os_str().as_bytes())?;
    if unsafe { renameat2(AT_FDCWD, a.as_ptr(), AT_FDCWD, b.as_ptr(), RENAME_NOREPLACE) } == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    // EINVAL, ENOSYS: the file system has no RENAME_NOREPLACE
    if matches!(e.raw_os_error(), Some(22) | Some(38)) {
        if fs::symlink_metadata(to).is_ok() {
            return Err(io::Error::from_raw_os_error(17));
        }
        return fs::rename(from, to);
    }
    Err(e)
}

/// Copies the file or folder `src` to `dst`, following `src` if it is a
/// symbolic link.
fn copy_top(src: &Path, dst: &Path, replace: bool) -> io::Result<()> {
    let m = fs::metadata(src)?;
    if m.is_dir() {
        copy_dir(src, dst, &m)
    } else if m.is_file() {
        copy_file(src, dst, &m, replace)
    } else {
        Err(io::Error::new(io::ErrorKind::Other, "not a regular file"))
    }
}

fn copy_dir(src: &Path, dst: &Path, m: &fs::Metadata) -> io::Result<()> {
    fs::create_dir(dst)?;
    for e in fs::read_dir(src)? {
        let e = e?;
        let (from, to) = (e.path(), dst.join(e.file_name()));
        let em = fs::symlink_metadata(&from)?;
        if em.file_type().is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(&from)?, &to)?;
        } else if em.is_dir() {
            copy_dir(&from, &to, &em)?;
        } else if em.is_file() {
            copy_file(&from, &to, &em, false)?;
        }
    }
    fs::set_permissions(dst, m.permissions())?;
    set_times(dst, m)
}

fn copy_file(src: &Path, dst: &Path, m: &fs::Metadata, replace: bool) -> io::Result<()> {
    let dir = dst.parent().unwrap_or(Path::new("."));
    let tmp = dir.join(format!(".{}.picman-{}.tmp", name_of(dst), std::process::id()));
    let r = fs::copy(src, &tmp).and_then(|_| set_times(&tmp, m)).and_then(|_| place(&tmp, dst, replace));
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

fn set_times(p: &Path, m: &fs::Metadata) -> io::Result<()> {
    let mut t = FileTimes::new();
    if let Ok(x) = m.modified() {
        t = t.set_modified(x);
    }
    if let Ok(x) = m.accessed() {
        t = t.set_accessed(x);
    }
    fs::File::open(p)?.set_times(t)
}

/// "1.2 MB" for a byte count.
pub fn human(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
    let (mut v, mut u) = (n as f64, 0);
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 { format!("{n} B") } else { format!("{v:.1} {}", UNITS[u]) }
}
