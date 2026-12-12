//! picman: a read-only picture browser for X11.
//!
//! A path box on top and a thumbnail grid below. Enter or double-click opens
//! a directory, or opens a picture in feh. Nothing in picman modifies, moves
//! or deletes files; its only writes are thumbnails in the shared cache.
//!
//! Usage: picman [-name INSTANCE] [-size 128|256|512|1024] [DIR]
//!        picman --thumbs DIR...
//!            pre-generate missing 128 and 256 px thumbnails, recursively

#![allow(non_upper_case_globals)]

mod ffi;
mod thumb;

use ffi::*;
use std::cmp::Ordering;
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CString};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use thumb::{Thumb, SIZES};

const BG: u32 = 0x1c1c1c;
const ENTRY_BG: u32 = 0x2a2a2a;
const LINE: u32 = 0x3a3a3a;
const ACCENT: u32 = 0x4a7ab0;
const SEL: u32 = 0x35618f;
const SEL_UNFOCUSED: u32 = 0x3a3a3a;
const FG: u32 = 0xdddddd;
const DIM: u32 = 0x777777;
const FOLDER: u32 = 0xc8a24a;
const ERR: u32 = 0xff6b6b;
const SCROLLBAR: u32 = 0x5a5a5a;
const FONT: &str = "sans-10";

const PAD: i32 = 6;
const MARGIN: i32 = 8;
const DOUBLE_CLICK_MS: u64 = 400;
/// Memory for decoded thumbnails. Once more than fit in it are held, those
/// far from the visible range are dropped and reloaded from the cache when
/// scrolled back into view.
const THUMB_BUDGET: usize = 300 << 20;
/// A type-ahead search ends after this long without typing.
const FIND_TIMEOUT: Duration = Duration::from_secs(30);
const HISTORY_MAX: usize = 200;

type Result_ = (u64, usize, Option<Thumb>);

// ---------------------------------------------------------------- loader

/// Work list for the thumbnail threads: one slot per directory item, taken
/// in the visible range first and then in order.
struct LState {
    gen: u64,
    si: usize,
    paths: Vec<Option<PathBuf>>,
    taken: Vec<bool>,
    next: usize,
    vis: (usize, usize),
}

impl LState {
    fn pick(&mut self) -> Option<usize> {
        let n = self.paths.len();
        for i in self.vis.0..self.vis.1.min(n) {
            if !self.taken[i] {
                self.taken[i] = true;
                return Some(i);
            }
        }
        while self.next < n && self.taken[self.next] {
            self.next += 1;
        }
        if self.next < n {
            self.taken[self.next] = true;
            return Some(self.next);
        }
        None
    }
}

struct Loader {
    m: Mutex<LState>,
    cv: Condvar,
}

impl Loader {
    fn start(tx: mpsc::Sender<Result_>, wake: UnixStream) -> Arc<Loader> {
        let l = Arc::new(Loader {
            m: Mutex::new(LState { gen: 0, si: 0, paths: vec![], taken: vec![], next: 0, vis: (0, 0) }),
            cv: Condvar::new(),
        });
        let wake = Arc::new(wake);
        for _ in 0..worker_count() {
            let (l, tx, wake) = (l.clone(), tx.clone(), wake.clone());
            std::thread::spawn(move || loop {
                let (gen, si, i, path) = {
                    let mut s = l.m.lock().unwrap();
                    loop {
                        if let Some(i) = s.pick() {
                            break (s.gen, s.si, i, s.paths[i].clone().unwrap());
                        }
                        s = l.cv.wait(s).unwrap();
                    }
                };
                let t = thumb::thumbnail(&path, si, BG);
                if tx.send((gen, i, t)).is_err() {
                    return;
                }
                let _ = (&*wake).write(&[1]);
            });
        }
        l
    }

    fn set_jobs(&self, paths: Vec<Option<PathBuf>>, si: usize) -> u64 {
        let mut s = self.m.lock().unwrap();
        s.gen += 1;
        s.si = si;
        s.taken = paths.iter().map(|p| p.is_none()).collect();
        s.paths = paths;
        s.next = 0;
        s.vis = (0, 0);
        self.cv.notify_all();
        s.gen
    }

    fn set_visible(&self, vis: (usize, usize)) {
        self.m.lock().unwrap().vis = vis;
    }

    fn request(&self, idx: &[usize]) {
        let mut s = self.m.lock().unwrap();
        for &i in idx {
            s.taken[i] = false;
            s.next = s.next.min(i);
        }
        self.cv.notify_all();
    }
}

// ---------------------------------------------------------------- helpers

/// Thumbnail threads: two per core, so one can decode while the other waits
/// for the disk.
pub fn worker_count() -> usize {
    2 * std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2)
}

/// Case-insensitive comparison with digit runs compared as numbers.
fn natcmp(a: &str, b: &str) -> Ordering {
    let (a, b): (Vec<char>, Vec<char>) = (a.to_lowercase().chars().collect(), b.to_lowercase().chars().collect());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let na: String = a[si..i].iter().collect::<String>().trim_start_matches('0').to_string();
            let nb: String = b[sj..j].iter().collect::<String>().trim_start_matches('0').to_string();
            let o = na.len().cmp(&nb.len()).then(na.cmp(&nb));
            if o != Ordering::Equal {
                return o;
            }
        } else {
            if a[i] != b[j] {
                return a[i].cmp(&b[j]);
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

/// Lexical normalisation: resolves "." and ".." without following symlinks.
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::from("/");
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(x) => out.push(x),
            _ => {}
        }
    }
    out
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

fn err_text(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.find(" (os error") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

fn prev_char(s: &str, i: usize) -> usize {
    s[..i].char_indices().next_back().map(|(k, _)| k).unwrap_or(0)
}

fn next_char(s: &str, i: usize) -> usize {
    s[i..].chars().next().map(|c| i + c.len_utf8()).unwrap_or(i)
}

// ---------------------------------------------------------------- app

enum Th {
    NotImage,
    Pending,
    Have(Thumb),
    Dropped,
    Failed,
}

struct Item {
    name: String,
    path: PathBuf,
    is_dir: bool,
    label: Option<String>,
    thumb: Th,
}

struct App {
    d: *mut Display,
    win: Window,
    vis: *mut Visual,
    depth: c_int,
    gc: GC,
    back: Pixmap,
    draw: *mut XftDraw,
    font: *mut XftFont,
    col_fg: XftColor,
    col_dim: XftColor,
    col_err: XftColor,
    ic: XIC,
    a_delete: Atom,
    a_clipboard: Atom,
    a_utf8: Atom,
    a_sel: Atom,
    a_net_name: Atom,
    w: i32,
    h: i32,
    font_h: i32,
    entry_h: i32,
    si: usize,
    size: i32,
    cell_w: i32,
    cell_h: i32,

    cwd: PathBuf,
    items: Vec<Item>,
    sel: usize,
    scroll: i32,
    entry: String,
    cur: usize,
    entry_all: bool,
    entry_tx: i32,
    focus_entry: bool,
    err: Option<String>,

    loader: Arc<Loader>,
    rx: mpsc::Receiver<Result_>,
    wake_r: UnixStream,
    gen: u64,
    visible: (usize, usize),
    loaded: usize,

    /// Type-ahead: the letters typed (lowercased), the prefix currently
    /// matched against names, and whether anything matched.
    find: String,
    find_pat: String,
    /// Visited directories with the item that was selected in each.
    hist_back: Vec<(PathBuf, Option<PathBuf>)>,
    hist_fwd: Vec<(PathBuf, Option<PathBuf>)>,
    has_dir: bool,
    find_time: Instant,
    find_miss: bool,

    last_click: (u64, usize),
    dragging_bar: bool,
    dirty: bool,
    quit: bool,
}

unsafe fn xft_color(d: *mut Display, v: *mut Visual, cmap: Colormap, rgb: u32) -> XftColor {
    let c = XRenderColor {
        red: (((rgb >> 16) & 255) * 257) as u16,
        green: (((rgb >> 8) & 255) * 257) as u16,
        blue: ((rgb & 255) * 257) as u16,
        alpha: 0xffff,
    };
    let mut out = XftColor { pixel: 0, color: c };
    XftColorAllocValue(d, v, cmap, &c, &mut out);
    out
}

impl App {
    unsafe fn new(instance: &str) -> App {
        setlocale(LC_CTYPE, c"".as_ptr());
        let d = XOpenDisplay(null());
        if d.is_null() {
            eprintln!("picman: cannot open X display");
            std::process::exit(1);
        }
        let scr = XDefaultScreen(d);
        let root = XRootWindow(d, scr);
        let vis = XDefaultVisual(d, scr);
        let cmap = XDefaultColormap(d, scr);
        let depth = XDefaultDepth(d, scr);
        let (w, h) = (1100, 750);
        let win = XCreateSimpleWindow(d, root, 0, 0, w as c_uint, h as c_uint, 0, 0, BG as c_ulong);
        XSelectInput(d, win, KeyPressMask | ButtonPressMask | ButtonReleaseMask | Button1MotionMask
            | ExposureMask | StructureNotifyMask | FocusChangeMask);
        let name = CString::new(instance).unwrap_or_default();
        let mut hint = XClassHint { res_name: name.as_ptr() as *mut c_char, res_class: c"Picman".as_ptr() as *mut c_char };
        XSetClassHint(d, win, &mut hint);
        let atom = |s: &std::ffi::CStr| XInternAtom(d, s.as_ptr(), 0);
        let mut a_delete = atom(c"WM_DELETE_WINDOW");
        XSetWMProtocols(d, win, &mut a_delete, 1);

        let font = XftFontOpenName(d, scr, CString::new(FONT).unwrap().as_ptr());
        if font.is_null() {
            eprintln!("picman: cannot open font {FONT}");
            std::process::exit(1);
        }
        let font_h = (*font).ascent + (*font).descent;
        let back = XCreatePixmap(d, win, w as c_uint, h as c_uint, depth as c_uint);
        let draw = XftDrawCreate(d, back, vis, cmap);
        let gc = XCreateGC(d, win, 0, null_mut());

        XSetLocaleModifiers(c"".as_ptr());
        let mut im = XOpenIM(d, null_mut(), null_mut(), null_mut());
        if im.is_null() {
            XSetLocaleModifiers(c"@im=none".as_ptr());
            im = XOpenIM(d, null_mut(), null_mut(), null_mut());
        }
        let ic = if im.is_null() {
            null_mut()
        } else {
            XCreateIC(im, c"inputStyle".as_ptr(), XIMPreeditNothing | XIMStatusNothing,
                      c"clientWindow".as_ptr(), win, c"focusWindow".as_ptr(), win, null::<c_void>())
        };

        let (tx, rx) = mpsc::channel();
        let (wake_r, wake_w) = UnixStream::pair().expect("socketpair");
        wake_r.set_nonblocking(true).ok();
        wake_w.set_nonblocking(true).ok();
        let loader = Loader::start(tx, wake_w);

        XMapWindow(d, win);
        App {
            d, win, vis, depth, gc, back, draw, font,
            col_fg: xft_color(d, vis, cmap, FG),
            col_dim: xft_color(d, vis, cmap, DIM),
            col_err: xft_color(d, vis, cmap, ERR),
            ic,
            a_delete,
            a_clipboard: atom(c"CLIPBOARD"),
            a_utf8: atom(c"UTF8_STRING"),
            a_sel: atom(c"PICMAN_SELECTION"),
            a_net_name: atom(c"_NET_WM_NAME"),
            w, h, font_h,
            entry_h: font_h + 14,
            si: 0,
            size: 0,
            cell_w: 0,
            cell_h: 0,
            cwd: PathBuf::from("/"),
            items: vec![],
            sel: 0,
            scroll: 0,
            entry: String::new(),
            cur: 0,
            entry_all: false,
            entry_tx: 8,
            focus_entry: false,
            err: None,
            loader, rx, wake_r,
            gen: 0,
            visible: (0, 0),
            loaded: 0,
            find: String::new(),
            find_pat: String::new(),
            hist_back: vec![],
            hist_fwd: vec![],
            has_dir: false,
            find_time: Instant::now(),
            find_miss: false,
            last_click: (0, usize::MAX),
            dragging_bar: false,
            dirty: true,
            quit: false,
        }
    }

    // ------------------------------------------------------------ layout

    fn keep_max(&self) -> usize {
        (THUMB_BUDGET / (self.size * self.size * 4) as usize).clamp(30, 1500)
    }

    fn keep_near(&self) -> usize {
        self.keep_max() / 3
    }

    /// Switches to thumbnail size SIZES[si], keeping the selection in view.
    fn set_size(&mut self, si: usize) {
        if si == self.si && self.size != 0 {
            return;
        }
        self.si = si;
        self.size = SIZES[si].0;
        self.cell_w = self.size + 2 * PAD;
        self.cell_h = PAD + self.size + 4 + self.font_h + PAD;
        if self.items.is_empty() {
            return;
        }
        for it in &mut self.items {
            it.label = None;
            if !it.is_dir {
                it.thumb = Th::Pending;
            }
        }
        self.loaded = 0;
        self.gen = self.loader.set_jobs(
            self.items.iter().map(|it| (!it.is_dir).then(|| it.path.clone())).collect(), si);
        self.center_on(self.sel);
        self.dirty = true;
    }

    fn center_on(&mut self, i: usize) {
        let top = MARGIN + (i / self.cols()) as i32 * self.cell_h;
        self.scroll = top - (self.view_h() - self.cell_h) / 2;
        self.clamp_scroll();
    }

    fn cols(&self) -> usize {
        ((self.w - 2 * MARGIN) / self.cell_w).max(1) as usize
    }

    fn x_off(&self) -> i32 {
        (self.w - self.cols() as i32 * self.cell_w) / 2
    }

    fn view_h(&self) -> i32 {
        (self.h - self.entry_h).max(1)
    }

    fn content_h(&self) -> i32 {
        let rows = self.items.len().div_ceil(self.cols()) as i32;
        rows * self.cell_h + 2 * MARGIN
    }

    fn clamp_scroll(&mut self) {
        let max = (self.content_h() - self.view_h()).max(0);
        self.scroll = self.scroll.clamp(0, max);
    }

    fn item_pos(&self, i: usize) -> (i32, i32) {
        let cols = self.cols();
        let (r, c) = ((i / cols) as i32, (i % cols) as i32);
        (self.x_off() + c * self.cell_w, self.entry_h + MARGIN + r * self.cell_h - self.scroll)
    }

    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if y < self.entry_h {
            return None;
        }
        let cx = x - self.x_off();
        let cy = y - self.entry_h - MARGIN + self.scroll;
        if cx < 0 || cy < 0 || cx >= self.cols() as i32 * self.cell_w {
            return None;
        }
        let i = (cy / self.cell_h) as usize * self.cols() + (cx / self.cell_w) as usize;
        (i < self.items.len()).then_some(i)
    }

    fn visible_range(&self) -> (usize, usize) {
        let cols = self.cols();
        let first = ((self.scroll - MARGIN).max(0) / self.cell_h) as usize;
        let last = ((self.scroll + self.view_h()) / self.cell_h) as usize + 1;
        ((first * cols).min(self.items.len()), (last * cols).min(self.items.len()))
    }

    fn ensure_visible(&mut self, i: usize) {
        let top = MARGIN + (i / self.cols()) as i32 * self.cell_h;
        if top - MARGIN < self.scroll {
            self.scroll = top - MARGIN;
        } else if top + self.cell_h + MARGIN > self.scroll + self.view_h() {
            self.scroll = top + self.cell_h + MARGIN - self.view_h();
        }
        self.clamp_scroll();
    }

    fn page_items(&self) -> usize {
        (self.view_h() / self.cell_h).max(1) as usize * self.cols()
    }

    // ------------------------------------------------------------ navigation

    fn resolve(&self, text: &str) -> PathBuf {
        let t = text.trim();
        let p = if t == "~" {
            home()
        } else if let Some(rest) = t.strip_prefix("~/") {
            home().join(rest)
        } else if t.is_empty() {
            PathBuf::from("/")
        } else {
            self.cwd.join(t)
        };
        normalize(&p)
    }

    fn go(&mut self, text: &str) {
        let p = self.resolve(text);
        if let Ok(m) = std::fs::metadata(&p) {
            if m.is_file() && thumb::is_image(p.as_os_str().as_bytes()) {
                let dir = p.parent().unwrap_or(Path::new("/")).to_path_buf();
                self.navigate(dir, Some(p));
                return;
            }
        }
        self.navigate(p, None);
    }

    /// The current directory and selected item, as kept in the history.
    fn here(&self) -> (PathBuf, Option<PathBuf>) {
        (self.cwd.clone(), self.items.get(self.sel).map(|it| it.path.clone()))
    }

    /// Opens a directory and records the one left behind in the back history.
    fn navigate(&mut self, dir: PathBuf, select: Option<PathBuf>) {
        let here = self.here();
        let had_dir = self.has_dir;
        if self.open_dir(dir, select) && had_dir && here.0 != self.cwd {
            self.hist_back.push(here);
            if self.hist_back.len() > HISTORY_MAX {
                self.hist_back.remove(0);
            }
            self.hist_fwd.clear();
        }
    }

    /// Alt+Left / Alt+Right: steps back or forward through visited directories.
    fn history(&mut self, back: bool) {
        let target = if back { self.hist_back.pop() } else { self.hist_fwd.pop() };
        let Some((dir, select)) = target else { return };
        let here = self.here();
        if self.open_dir(dir, select) {
            if back { self.hist_fwd.push(here) } else { self.hist_back.push(here) }
        }
    }

    /// Lists `dir` into the grid, selecting `select` if given. Returns false,
    /// with the reason shown in the path box, if the directory cannot be read.
    fn open_dir(&mut self, dir: PathBuf, select: Option<PathBuf>) -> bool {
        self.dirty = true;
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) => {
                self.err = Some(err_text(&e));
                return false;
            }
        };
        let (mut dirs, mut imgs) = (vec![], vec![]);
        for e in rd.flatten() {
            let name = e.file_name();
            if name.as_bytes().starts_with(b".") {
                continue;
            }
            let path = e.path();
            let Ok(mut ft) = e.file_type().map(|f| (f.is_dir(), f.is_file(), f.is_symlink())) else { continue };
            if ft.2 {
                match std::fs::metadata(&path) {
                    Ok(m) => ft = (m.is_dir(), m.is_file(), true),
                    Err(_) => continue,
                }
            }
            let item = |is_dir| Item {
                name: name.to_string_lossy().into_owned(),
                path: path.clone(),
                is_dir,
                label: None,
                thumb: if is_dir { Th::NotImage } else { Th::Pending },
            };
            if ft.0 {
                dirs.push(item(true));
            } else if ft.1 && thumb::is_image(name.as_bytes()) {
                imgs.push(item(false));
            }
        }
        dirs.sort_by(|a, b| natcmp(&a.name, &b.name));
        imgs.sort_by(|a, b| natcmp(&a.name, &b.name));

        let mut items = Vec::with_capacity(dirs.len() + imgs.len() + 1);
        if dir != Path::new("/") {
            items.push(Item {
                name: "..".into(),
                path: dir.parent().unwrap_or(Path::new("/")).to_path_buf(),
                is_dir: true,
                label: None,
                thumb: Th::NotImage,
            });
        }
        items.extend(dirs);
        items.extend(imgs);

        self.gen = self.loader.set_jobs(
            items.iter().map(|it| (!it.is_dir).then(|| it.path.clone())).collect(), self.si);
        self.items = items;
        self.loaded = 0;
        self.cwd = dir;
        self.entry = self.cwd.to_string_lossy().into_owned();
        self.cur = self.entry.len();
        self.entry_all = false;
        self.err = None;
        self.sel = select
            .and_then(|s| self.items.iter().position(|it| it.path == s))
            .unwrap_or(0);
        self.end_find();
        self.scroll = 0;
        if MARGIN + (self.sel / self.cols() + 1) as i32 * self.cell_h > self.view_h() {
            self.center_on(self.sel);
        }
        self.set_title();
        self.has_dir = true;
        true
    }

    fn set_title(&self) {
        let t = format!("picman: {}", self.cwd.to_string_lossy());
        let c = CString::new(t.clone()).unwrap_or_default();
        unsafe {
            XStoreName(self.d, self.win, c.as_ptr());
            XChangeProperty(self.d, self.win, self.a_net_name, self.a_utf8, 8, PropModeReplace,
                            t.as_ptr(), t.len() as c_int);
        }
    }

    fn up(&mut self) {
        if self.cwd != Path::new("/") {
            let from = self.cwd.clone();
            self.navigate(from.parent().unwrap_or(Path::new("/")).to_path_buf(), Some(from));
        }
    }

    fn activate(&mut self, i: usize) {
        let Some(it) = self.items.get(i) else { return };
        if it.is_dir {
            let select = (it.name == "..").then(|| self.cwd.clone());
            self.navigate(it.path.clone(), select);
            return;
        }
        // Given only --start-at, feh loads the picture's whole directory, so
        // its own next/previous keys browse the folder. Pictures are zoomed
        // to fit the window, up or down.
        let mut cmd = Command::new("feh");
        cmd.args(["--auto-zoom", "--scale-down", "--sort", "name", "--version-sort", "--start-at"]);
        cmd.arg(&it.path);
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        unsafe {
            cmd.pre_exec(|| {
                setsid();
                Ok(())
            });
        }
        if let Err(e) = cmd.spawn() {
            self.err = Some(format!("feh: {}", err_text(&e)));
            self.dirty = true;
        }
    }

    // ------------------------------------------------------------ path box

    fn insert(&mut self, s: &str) {
        if self.entry_all {
            self.entry.clear();
            self.cur = 0;
            self.entry_all = false;
        }
        self.entry.insert_str(self.cur, s);
        self.cur += s.len();
        self.err = None;
    }

    fn complete(&mut self) {
        self.entry_all = false;
        let (dirpart, partial) = match self.entry.rfind('/') {
            Some(i) => (self.entry[..=i].to_string(), self.entry[i + 1..].to_string()),
            None => (String::new(), self.entry.clone()),
        };
        let dir = if dirpart.is_empty() { self.cwd.clone() } else { self.resolve(&dirpart) };
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        let mut matches: Vec<String> = rd
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                let ok = n.starts_with(&partial)
                    && (partial.starts_with('.') || !n.starts_with('.'))
                    && std::fs::metadata(e.path()).map(|m| m.is_dir()).unwrap_or(false);
                ok.then_some(n)
            })
            .collect();
        if matches.is_empty() {
            return;
        }
        matches.sort();
        let mut common: String = matches[0].clone();
        for m in &matches[1..] {
            let n = common.chars().zip(m.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
            common.truncate(n);
        }
        self.entry = dirpart + &common;
        if matches.len() == 1 {
            self.entry.push('/');
        }
        self.cur = self.entry.len();
        self.err = None;
    }

    fn paste(&mut self, selection: Atom) {
        unsafe {
            XConvertSelection(self.d, selection, self.a_utf8, self.a_sel, self.win, 0);
        }
    }

    fn on_selection(&mut self, ev: &XSelectionEvent) {
        if ev.property == 0 {
            return;
        }
        let (mut ty, mut fmt, mut n, mut after, mut data) = (0, 0, 0, 0, null_mut());
        unsafe {
            XGetWindowProperty(self.d, self.win, ev.property, 0, 1 << 16, 1, 0, &mut ty, &mut fmt, &mut n,
                               &mut after, &mut data);
            if data.is_null() {
                return;
            }
            let bytes = std::slice::from_raw_parts(data, if fmt == 8 { n as usize } else { 0 });
            let text = String::from_utf8_lossy(bytes).lines().next().unwrap_or("").trim().to_string();
            XFree(data as *mut c_void);
            if !text.is_empty() {
                self.focus_entry = true;
                self.insert(&text);
                self.dirty = true;
            }
        }
    }

    fn entry_key(&mut self, ks: KeySym, text: &str, ctrl: bool, shift: bool) {
        match ks {
            XK_Return | XK_KP_Enter => {
                let t = self.entry.clone();
                self.go(&t);
                if self.err.is_none() {
                    self.focus_entry = false;
                }
            }
            XK_Escape => {
                self.entry = self.cwd.to_string_lossy().into_owned();
                self.cur = self.entry.len();
                self.entry_all = false;
                self.err = None;
                self.focus_entry = false;
            }
            XK_Down => self.focus_entry = false,
            XK_Tab => self.complete(),
            XK_BackSpace => {
                if self.entry_all {
                    self.insert("");
                } else if self.cur > 0 {
                    let p = prev_char(&self.entry, self.cur);
                    self.entry.replace_range(p..self.cur, "");
                    self.cur = p;
                }
                self.err = None;
            }
            XK_Delete => {
                if self.entry_all {
                    self.insert("");
                } else if self.cur < self.entry.len() {
                    let n = next_char(&self.entry, self.cur);
                    self.entry.replace_range(self.cur..n, "");
                }
                self.err = None;
            }
            XK_Left => {
                self.cur = if self.entry_all { 0 } else { prev_char(&self.entry, self.cur) };
                self.entry_all = false;
            }
            XK_Right => {
                self.cur = if self.entry_all { self.entry.len() } else { next_char(&self.entry, self.cur) };
                self.entry_all = false;
            }
            XK_Home => {
                self.cur = 0;
                self.entry_all = false;
            }
            XK_End => {
                self.cur = self.entry.len();
                self.entry_all = false;
            }
            XK_Insert if shift => self.paste(XA_PRIMARY),
            _ if ctrl => match ks {
                0x61 => {
                    self.cur = 0;
                    self.entry_all = false;
                }
                0x65 => {
                    self.cur = self.entry.len();
                    self.entry_all = false;
                }
                0x75 => {
                    let c = if self.entry_all { self.entry.len() } else { self.cur };
                    self.entry.replace_range(..c, "");
                    self.cur = 0;
                    self.entry_all = false;
                }
                0x77 => {
                    let c = if self.entry_all { self.entry.len() } else { self.cur };
                    let s = self.entry[..c].trim_end_matches('/');
                    let start = s.rfind('/').map(|i| i + 1).unwrap_or(0);
                    self.entry.replace_range(start..c, "");
                    self.cur = start;
                    self.entry_all = false;
                }
                0x76 => self.paste(self.a_clipboard),
                _ => {}
            },
            _ => {
                if !text.is_empty() && !text.chars().any(|c| c.is_control()) {
                    self.insert(text);
                }
            }
        }
    }

    fn grid_key(&mut self, ks: KeySym, text: &str, alt: bool) {
        let n = self.items.len();
        let cols = self.cols();
        let old = self.sel;
        if self.find_active() {
            match ks {
                XK_BackSpace => {
                    self.find.pop();
                    if self.find.is_empty() {
                        self.end_find();
                    } else {
                        self.type_ahead("");
                    }
                    return;
                }
                XK_Escape => return self.end_find(),
                _ => {}
            }
        }
        match ks {
            XK_BackSpace => return self.up(),
            XK_Up if alt => return self.up(),
            XK_Return | XK_KP_Enter => {
                self.end_find();
                return self.activate(self.sel);
            }
            _ if n == 0 => {}
            XK_Left => self.sel = self.sel.saturating_sub(1),
            XK_Right => self.sel = (self.sel + 1).min(n - 1),
            XK_Up => self.sel = self.sel.checked_sub(cols).unwrap_or(self.sel),
            XK_Down => {
                if self.sel + cols < n {
                    self.sel += cols;
                } else if self.sel / cols < (n - 1) / cols {
                    self.sel = n - 1;
                }
            }
            XK_Page_Up => self.sel = self.sel.saturating_sub(self.page_items()),
            XK_Page_Down => self.sel = (self.sel + self.page_items()).min(n - 1),
            XK_Home => self.sel = 0,
            XK_End => self.sel = n - 1,
            _ => {}
        }
        if text == "/" || text == "~" {
            self.end_find();
            self.focus_entry = true;
            self.entry = text.to_string();
            self.cur = self.entry.len();
            self.entry_all = false;
            self.err = None;
        } else if !text.is_empty() && !text.chars().any(|c| c.is_control()) {
            self.type_ahead(text);
        }
        if self.sel != old {
            self.ensure_visible(self.sel);
        }
    }

    /// Adds `text` to the type-ahead search and selects the first item whose
    /// name starts with the letters typed so far. Repeating one letter steps
    /// through the items starting with it.
    fn type_ahead(&mut self, text: &str) {
        if !self.find_active() {
            self.find.clear();
        }
        self.find_time = Instant::now();
        self.find.push_str(&text.to_lowercase());
        let starts = |it: &Item, p: &str| it.name != ".." && it.name.to_lowercase().starts_with(p);
        self.find_pat = self.find.clone();
        let mut found = self.items.iter().position(|it| starts(it, &self.find));
        if found.is_none() {
            let mut cs = self.find.chars();
            let c = cs.next().unwrap_or(' ');
            if self.find.chars().count() > 1 && cs.all(|x| x == c) {
                let one = c.to_string();
                let n = self.items.len();
                found = (1..=n).map(|k| (self.sel + k) % n).find(|&i| starts(&self.items[i], &one));
                if found.is_some() {
                    self.find_pat = one;
                }
            }
        }
        self.find_miss = found.is_none();
        if let Some(i) = found {
            self.sel = i;
            self.ensure_visible(i);
        }
    }

    fn end_find(&mut self) {
        self.find.clear();
        self.find_pat.clear();
        self.find_miss = false;
    }

    fn find_active(&self) -> bool {
        !self.find.is_empty() && self.find_time.elapsed() <= FIND_TIMEOUT
    }

    // ------------------------------------------------------------ events

    unsafe fn lookup(&self, kev: *mut XInputEvent) -> (KeySym, String) {
        let mut buf = [0u8; 64];
        let mut ks: KeySym = 0;
        let n;
        if self.ic.is_null() {
            n = XLookupString(kev, buf.as_mut_ptr() as *mut c_char, buf.len() as c_int, &mut ks, null_mut());
        } else {
            let mut st = 0;
            let r = Xutf8LookupString(self.ic, kev, buf.as_mut_ptr() as *mut c_char, buf.len() as c_int,
                                      &mut ks, &mut st);
            n = if st == XLookupChars || st == XLookupBoth { r } else { 0 };
            if st == XLookupChars {
                ks = 0;
            }
        }
        let text = if n > 0 { String::from_utf8_lossy(&buf[..n as usize]).into_owned() } else { String::new() };
        (ks, text)
    }

    fn scroll_bar_drag(&mut self, y: i32) {
        let frac = (y - self.entry_h) as f64 / self.view_h() as f64;
        self.scroll = (frac * self.content_h() as f64) as i32 - self.view_h() / 2;
        self.clamp_scroll();
        self.dirty = true;
    }

    fn entry_click(&mut self, x: i32) {
        let target = x - self.entry_tx;
        let mut best = 0;
        for (i, _) in self.entry.char_indices().chain(std::iter::once((self.entry.len(), ' '))) {
            if self.text_w(&self.entry[..i]) <= target + 3 {
                best = i;
            } else {
                break;
            }
        }
        self.cur = best;
        self.entry_all = false;
    }

    unsafe fn handle(&mut self, ev: &mut XEvent) {
        match ev.kind() {
            KeyPress => {
                let kev = ev as *mut XEvent as *mut XInputEvent;
                let (ks, text) = self.lookup(kev);
                let st = (*kev).state;
                let (ctrl, shift, alt) = (st & ControlMask != 0, st & ShiftMask != 0, st & Mod1Mask != 0);
                self.dirty = true;
                if ctrl && ks == 0x6c {
                    self.end_find();
                    self.focus_entry = true;
                    self.entry_all = true;
                    self.cur = self.entry.len();
                } else if alt && (ks == XK_Left || ks == XK_Right) {
                    self.end_find();
                    self.focus_entry = false;
                    self.history(ks == XK_Left);
                } else if ctrl && matches!(ks, 0x3d | 0x2b | 0xffab) {
                    self.set_size((self.si + 1).min(SIZES.len() - 1));
                } else if ctrl && matches!(ks, 0x2d | 0x5f | 0xffad) {
                    self.set_size(self.si.saturating_sub(1));
                } else if self.focus_entry {
                    self.entry_key(ks, &text, ctrl, shift);
                } else {
                    self.grid_key(ks, &text, alt);
                }
            }
            ButtonPress => {
                let b = &*(ev as *const XEvent as *const XInputEvent);
                let (x, y) = (b.x, b.y);
                self.dirty = true;
                match b.detail {
                    1 if y < self.entry_h => {
                        self.end_find();
                        self.focus_entry = true;
                        self.entry_click(x);
                    }
                    1 if x >= self.w - 12 && self.content_h() > self.view_h() => {
                        self.dragging_bar = true;
                        self.scroll_bar_drag(y);
                    }
                    1 => {
                        self.focus_entry = false;
                        if let Some(i) = self.hit(x, y) {
                            self.sel = i;
                            let t = b.time as u64;
                            if self.last_click.1 == i && t.wrapping_sub(self.last_click.0) < DOUBLE_CLICK_MS {
                                self.last_click = (0, usize::MAX);
                                self.activate(i);
                            } else {
                                self.last_click = (t, i);
                            }
                        }
                    }
                    2 if y < self.entry_h => {
                        self.focus_entry = true;
                        self.entry_click(x);
                        self.paste(XA_PRIMARY);
                    }
                    4 => {
                        self.scroll -= self.cell_h / 2;
                        self.clamp_scroll();
                    }
                    5 => {
                        self.scroll += self.cell_h / 2;
                        self.clamp_scroll();
                    }
                    _ => {}
                }
            }
            ButtonRelease => self.dragging_bar = false,
            MotionNotify => {
                if self.dragging_bar {
                    let y = (*(ev as *const XEvent as *const XInputEvent)).y;
                    self.scroll_bar_drag(y);
                }
            }
            ConfigureNotify => {
                let c = &*(ev as *const XEvent as *const XConfigureEvent);
                if c.width != self.w || c.height != self.h {
                    self.w = c.width.max(1);
                    self.h = c.height.max(1);
                    XFreePixmap(self.d, self.back);
                    self.back = XCreatePixmap(self.d, self.win, self.w as c_uint, self.h as c_uint,
                                              self.depth as c_uint);
                    XftDrawChange(self.draw, self.back);
                    self.clamp_scroll();
                    self.dirty = true;
                }
            }
            Expose => self.dirty = true,
            FocusIn => {
                if !self.ic.is_null() {
                    XSetICFocus(self.ic);
                }
            }
            SelectionNotify => {
                let s = &*(ev as *const XEvent as *const XSelectionEvent);
                self.on_selection(s);
            }
            ClientMessage => {
                let c = &*(ev as *const XEvent as *const XClientMessageEvent);
                if c.data[0] as Atom == self.a_delete {
                    self.quit = true;
                }
            }
            _ => {}
        }
    }

    fn take_results(&mut self) {
        let mut buf = [0u8; 256];
        while let Ok(n) = (&self.wake_r).read(&mut buf) {
            if n == 0 {
                break;
            }
        }
        let (a, b) = self.visible;
        while let Ok((gen, i, t)) = self.rx.try_recv() {
            if gen != self.gen || i >= self.items.len() {
                continue;
            }
            let keep = self.keep_near();
            let near = i + keep >= a && i < b + keep;
            self.items[i].thumb = match t {
                None => Th::Failed,
                Some(t) if near => {
                    self.loaded += 1;
                    Th::Have(t)
                }
                Some(_) => Th::Dropped,
            };
            if i >= a && i < b {
                self.dirty = true;
            }
        }
    }

    // ------------------------------------------------------------ drawing

    fn text_w(&self, s: &str) -> i32 {
        let mut g = XGlyphInfo::default();
        unsafe { XftTextExtentsUtf8(self.d, self.font, s.as_ptr(), s.len() as c_int, &mut g) };
        g.x_off as i32
    }

    fn ellipsize(&self, s: &str, max: i32) -> String {
        if self.text_w(s) <= max {
            return s.to_string();
        }
        let ch: Vec<char> = s.chars().collect();
        let make = |k: usize| {
            let back = k / 2;
            let front = k - back;
            let mut r: String = ch[..front].iter().collect();
            r.push('…');
            r.extend(&ch[ch.len() - back..]);
            r
        };
        let (mut lo, mut hi) = (0, ch.len());
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            if self.text_w(&make(mid)) <= max {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        make(lo)
    }

    unsafe fn fill(&self, rgb: u32, x: i32, y: i32, w: i32, h: i32) {
        if w > 0 && h > 0 {
            XSetForeground(self.d, self.gc, rgb as c_ulong);
            XFillRectangle(self.d, self.back, self.gc, x, y, w as c_uint, h as c_uint);
        }
    }

    unsafe fn text(&self, c: &XftColor, x: i32, y: i32, s: &str) {
        XftDrawStringUtf8(self.draw, c, self.font, x, y, s.as_ptr(), s.len() as c_int);
    }

    unsafe fn draw_folder(&self, x: i32, y: i32) {
        let (cx, cy, k) = (x + self.size / 2, y + self.size / 2, self.size);
        self.fill(FOLDER, cx - k * 3 / 8, cy - k * 3 / 10, k * 3 / 10, k / 10);
        self.fill(FOLDER, cx - k * 3 / 8, cy - k * 2 / 9, k * 3 / 4, k * 8 / 15);
    }

    unsafe fn draw_placeholder(&self, x: i32, y: i32, failed: bool) {
        let (cx, cy) = (x + self.size / 2, y + self.size / 2);
        XSetForeground(self.d, self.gc, DIM as c_ulong);
        XDrawRectangle(self.d, self.back, self.gc, cx - 20, cy - 20, 40, 40);
        if failed {
            XDrawLine(self.d, self.back, self.gc, cx - 20, cy - 20, cx + 20, cy + 20);
            XDrawLine(self.d, self.back, self.gc, cx + 20, cy - 20, cx - 20, cy + 20);
        }
    }

    unsafe fn draw_frame(&mut self) {
        let (w, h) = (self.w, self.h);
        self.fill(BG, 0, 0, w, h);

        // Thumbnails that are wanted on screen but were dropped from memory.
        let (a, b) = self.visible_range();
        self.visible = (a, b);
        self.loader.set_visible((a, b));
        let mut want = vec![];
        for i in a..b {
            if let Th::Dropped = self.items[i].thumb {
                self.items[i].thumb = Th::Pending;
                want.push(i);
            }
        }
        if !want.is_empty() {
            self.loader.request(&want);
        }
        if self.loaded > self.keep_max() {
            let keep = self.keep_near();
            for (i, it) in self.items.iter_mut().enumerate() {
                if i + keep < a || i >= b + keep {
                    if let Th::Have(_) = it.thumb {
                        it.thumb = Th::Dropped;
                        self.loaded -= 1;
                    }
                }
            }
        }

        let finding = self.find_active() && !self.find_pat.is_empty() && !self.find_miss;
        for i in a..b {
            if self.items[i].label.is_none() {
                let l = self.ellipsize(&self.items[i].name, self.cell_w - 6);
                self.items[i].label = Some(l);
            }
            let (x, y) = self.item_pos(i);
            if i == self.sel {
                self.fill(if self.focus_entry { SEL_UNFOCUSED } else { SEL }, x, y, self.cell_w, self.cell_h);
            }
            let (ix, iy) = (x + PAD, y + PAD);
            let it = &self.items[i];
            match &it.thumb {
                Th::NotImage => self.draw_folder(ix, iy),
                Th::Have(t) => {
                    let img = XCreateImage(self.d, self.vis, self.depth as c_uint, ZPixmap, 0,
                                           t.px.as_ptr() as *mut c_char, t.w as c_uint, t.h as c_uint, 32, t.w * 4);
                    XPutImage(self.d, self.back, self.gc, img, 0, 0, ix + (self.size - t.w) / 2,
                              iy + (self.size - t.h) / 2, t.w as c_uint, t.h as c_uint);
                    XFree(img);
                }
                Th::Failed => self.draw_placeholder(ix, iy, true),
                Th::Pending | Th::Dropped => self.draw_placeholder(ix, iy, false),
            }
            let label = it.label.as_deref().unwrap_or("");
            let lw = self.text_w(label);
            let (lx, ly) = (x + (self.cell_w - lw) / 2, iy + self.size + 4 + (*self.font).ascent);
            let hit = finding && it.name != ".." && it.name.to_lowercase().starts_with(&self.find_pat);
            self.text(if hit { &self.col_err } else { &self.col_fg }, lx, ly, label);
            if hit {
                let k = self.find_pat.chars().count();
                let pre: String = label.chars().take(k).collect();
                self.fill(ERR, lx, ly + 2, self.text_w(&pre), 2);
            }
        }
        if self.items.is_empty() {
            self.text(&self.col_dim, MARGIN * 2, self.entry_h + MARGIN + self.font_h * 2, "no pictures here");
        }

        let (ch, vh) = (self.content_h(), self.view_h());
        if ch > vh {
            let bh = ((vh as i64 * vh as i64 / ch as i64) as i32).max(24);
            let by = self.entry_h + ((self.scroll as i64 * (vh - bh) as i64) / (ch - vh) as i64) as i32;
            self.fill(SCROLLBAR, w - 7, by, 5, bh);
        }

        // Path box, drawn last so it covers rows scrolled up under it.
        let eh = self.entry_h;
        self.fill(ENTRY_BG, 0, 0, w, eh);
        self.fill(if self.focus_entry { ACCENT } else { LINE }, 0, eh - 1, w, 1);
        let note = self.err.clone();
        let err_w = note.as_deref().map(|e| self.text_w(e) + 16).unwrap_or(0);
        let avail = (w - 16 - err_w).max(20);
        // During a type-ahead search the path box shows the current directory
        // followed by the typed letters, in red (grey when nothing matches).
        let typed = (self.find_active() && !self.focus_entry).then(|| self.find.clone());
        let path_part = match &typed {
            Some(_) if !self.entry.ends_with('/') => format!("{}/", self.entry),
            Some(_) => self.entry.clone(),
            None => String::new(),
        };
        let caret = match &typed {
            Some(t) => self.text_w(&path_part) + self.text_w(t),
            None => self.text_w(&self.entry[..self.cur]),
        };
        let tx = 8 - (caret - avail + 2).max(0);
        self.entry_tx = tx;
        let base = (eh - self.font_h) / 2 + (*self.font).ascent;
        if self.focus_entry && self.entry_all {
            self.fill(SEL, tx, (eh - self.font_h) / 2, self.text_w(&self.entry).min(avail), self.font_h);
        }
        let clip = XRectangle { x: 8, y: 0, width: avail as u16, height: eh as u16 };
        XftDrawSetClipRectangles(self.draw, 0, 0, &clip, 1);
        if let Some(t) = &typed {
            self.text(&self.col_fg, tx, base, &path_part);
            let px = tx + self.text_w(&path_part);
            self.text(if self.find_miss { &self.col_dim } else { &self.col_err }, px, base, t);
            self.fill(if self.find_miss { DIM } else { ERR }, px, base + 2, self.text_w(t), 2);
        } else {
            self.text(&self.col_fg, tx, base, &self.entry);
        }
        XftDrawSetClip(self.draw, null_mut());
        if self.focus_entry && !self.entry_all {
            self.fill(FG, tx + caret, (eh - self.font_h) / 2, 1, self.font_h);
        }
        if let Some(e) = &note {
            self.text(&self.col_err, w - err_w + 8, base, e);
        }

        XCopyArea(self.d, self.back, self.win, self.gc, 0, 0, w as c_uint, h as c_uint, 0, 0);
    }

    // ------------------------------------------------------------ main loop

    unsafe fn run(&mut self) {
        let mut ev = XEvent { pad: [0; 24] };
        let mut fds = [
            PollFd { fd: XConnectionNumber(self.d), events: POLLIN, revents: 0 },
            PollFd { fd: self.wake_r.as_raw_fd(), events: POLLIN, revents: 0 },
        ];
        loop {
            // Every queued event is handled before the next repaint, so a burst
            // of scroll events costs one frame.
            while XPending(self.d) > 0 {
                XNextEvent(self.d, &mut ev);
                if XFilterEvent(&mut ev, 0) != 0 {
                    continue;
                }
                self.handle(&mut ev);
                if self.quit {
                    return;
                }
            }
            self.take_results();
            if self.dirty {
                self.dirty = false;
                self.draw_frame();
            }
            XFlush(self.d);
            if XEventsQueued(self.d, 0) > 0 {
                continue;
            }
            // While a type-ahead search is active, wake up when it expires.
            let timeout = if self.find_active() {
                self.dirty = true;
                (FIND_TIMEOUT.saturating_sub(self.find_time.elapsed()).as_millis() as c_int) + 1
            } else {
                -1
            };
            poll(fds.as_mut_ptr(), 2, timeout);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let size_index = |v: &str| match SIZES.iter().position(|s| s.0.to_string() == v || s.1 == v) {
        Some(i) => i,
        None => {
            eprintln!("picman: size must be one of 128, 256, 512, 1024");
            std::process::exit(2);
        }
    };
    if args.get(1).map(String::as_str) == Some("--thumbs") {
        if args.len() < 3 {
            eprintln!("usage: picman --thumbs DIR...");
            std::process::exit(2);
        }
        thumb::pregenerate(&args[2..]);
        return;
    }
    let mut instance = "picman".to_string();
    let mut dir = None;
    let mut si = 0;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "-name" && i + 1 < args.len() {
            instance = args[i + 1].clone();
            i += 2;
        } else if args[i] == "-size" && i + 1 < args.len() {
            si = size_index(&args[i + 1]);
            i += 2;
        } else {
            dir = Some(args[i].clone());
            i += 1;
        }
    }
    unsafe {
        signal(SIGCHLD, SIG_IGN);
        let mut app = App::new(&instance);
        app.set_size(si);
        let cwd = std::env::current_dir().unwrap_or_else(|_| home());
        app.cwd = cwd.clone();
        let start = dir.unwrap_or_else(|| cwd.to_string_lossy().into_owned());
        app.go(&start);
        if app.err.is_some() {
            let e = app.err.take();
            app.open_dir(normalize(&cwd), None);
            app.err = e;
        }
        app.run();
    }
}
