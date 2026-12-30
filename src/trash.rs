//! Moving files to the trash, as the freedesktop.org Trash specification
//! describes, so file managers, `gio trash` and trash-cli can list and
//! restore them.
//!
//! A file in the same file system as the home trash
//! ($XDG_DATA_HOME/Trash) goes there. A file on another file system goes to
//! that file system's own trash at its top directory: `.Trash/$uid` when
//! the administrator has made a sticky `.Trash`, else `.Trash-$uid`. A file
//! is always renamed into the trash, never copied, so trashing is quick and
//! a file that cannot be renamed into a trash stays where it is.

use crate::ffi::*;
use crate::thumb;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

fn home_trash() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| crate::home().join(".local/share"));
    data.join("Trash")
}

/// Makes `dir` with mode 0700 unless it exists.
fn make_dir(dir: &Path) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        r => r,
    }
}

/// A usable trash directory: a real directory (not a symbolic link) owned
/// by the user, with `files` and `info` in it.
fn ready(trash: &Path, uid: u32) -> io::Result<PathBuf> {
    make_dir(trash)?;
    let m = fs::symlink_metadata(trash)?;
    if !m.is_dir() || m.uid() != uid {
        return Err(io::Error::new(io::ErrorKind::Other, "unsafe trash directory"));
    }
    make_dir(&trash.join("files"))?;
    make_dir(&trash.join("info"))?;
    Ok(trash.to_path_buf())
}

/// The top directory of the file system holding `dir`: the highest
/// ancestor on the same device.
fn top_dir(dir: &Path, dev: u64) -> PathBuf {
    let mut top = dir.to_path_buf();
    while let Some(up) = top.parent() {
        match fs::metadata(up) {
            Ok(m) if m.dev() == dev => top = up.to_path_buf(),
            _ => break,
        }
    }
    top
}

/// The trash for a file in directory `dir` on device `dev`, and the top
/// directory its trashinfo paths are relative to (none for the home trash,
/// whose paths are absolute).
fn trash_for(dir: &Path, dev: u64, uid: u32) -> io::Result<(PathBuf, Option<PathBuf>)> {
    let home = home_trash();
    if let Some(parent) = home.parent() {
        fs::create_dir_all(parent)?;
    }
    let home = ready(&home, uid)?;
    if fs::metadata(&home)?.dev() == dev {
        return Ok((home, None));
    }
    let top = top_dir(dir, dev);
    let admin = top.join(".Trash");
    if let Ok(m) = fs::symlink_metadata(&admin) {
        if m.is_dir() && m.permissions().mode() & 0o1000 != 0 {
            if let Ok(t) = ready(&admin.join(uid.to_string()), uid) {
                return Ok((t, Some(top)));
            }
        }
    }
    let t = ready(&top.join(format!(".Trash-{uid}")), uid)
        .map_err(|e| io::Error::new(e.kind(), format!("no trash on this disk ({})", crate::err_text(&e))))?;
    Ok((t, Some(top)))
}

/// Local time as the trashinfo DeletionDate wants it.
fn now_text() -> String {
    let t = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    unsafe { localtime_r(&t, &mut tm) };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min, tm.sec)
}

/// Moves `path` to the trash.
pub fn trash(path: &Path) -> io::Result<()> {
    let uid = unsafe { getuid() };
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::Other, "cannot trash this"))?;
    let dir = fs::canonicalize(path.parent().unwrap_or(Path::new("/")))?;
    let path = dir.join(name);
    let dev = fs::symlink_metadata(&path)?.dev();
    let (trash, top) = trash_for(&dir, dev, uid)?;

    let shown = match &top {
        Some(top) => path.strip_prefix(top).map(Path::to_path_buf).unwrap_or_else(|_| path.clone()),
        None => path.clone(),
    };
    let encoded = &thumb::uri_of(&shown)["file://".len()..];
    let info = format!("[Trash Info]\nPath={encoded}\nDeletionDate={}\n", now_text());

    // The info file is made first, exclusively, to claim the name in the
    // trash; the same name with ".N" added is tried until one is free.
    let base = name.to_string_lossy().into_owned();
    for n in 1..10000 {
        let entry = if n == 1 { base.clone() } else { format!("{base}.{n}") };
        let info_path = trash.join("info").join(format!("{entry}.trashinfo"));
        let file_path = trash.join("files").join(&entry);
        if fs::symlink_metadata(&file_path).is_ok() {
            continue;
        }
        let mut f = match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&info_path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let r = f.write_all(info.as_bytes()).and_then(|_| f.sync_all()).and_then(|_| fs::rename(&path, &file_path));
        if r.is_err() {
            let _ = fs::remove_file(&info_path);
        }
        return r;
    }
    Err(io::Error::new(io::ErrorKind::Other, "trash is full of that name"))
}
