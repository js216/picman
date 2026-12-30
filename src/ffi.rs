//! Declarations for the system C libraries picman links against:
//! Xlib (window, input), Xft (antialiased text), libturbojpeg (fast JPEG
//! decoding), gdk-pixbuf (other image formats and PNG writing), GLib/GObject (memory management for gdk-pixbuf), libc.
//! Struct layouts are those of x86_64 Linux.
#![allow(non_upper_case_globals, non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};

pub type Display = c_void;
pub type Window = c_ulong;
pub type Drawable = c_ulong;
pub type Pixmap = c_ulong;
pub type Atom = c_ulong;
pub type KeySym = c_ulong;
pub type Colormap = c_ulong;
pub type Time = c_ulong;
pub type GC = *mut c_void;
pub type Visual = c_void;
pub type XImage = c_void;
pub type XIM = *mut c_void;
pub type XIC = *mut c_void;
pub type XftDraw = c_void;
pub type GdkPixbuf = c_void;

#[repr(C)]
pub struct XEvent {
    pub pad: [c_long; 24],
}

impl XEvent {
    pub fn kind(&self) -> c_int {
        self.pad[0] as c_int
    }
}

/// Layout shared by XKeyEvent, XButtonEvent and XMotionEvent; `detail` is
/// the keycode or the button number.
#[repr(C)]
pub struct XInputEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub root: Window,
    pub subwindow: Window,
    pub time: Time,
    pub x: c_int,
    pub y: c_int,
    pub x_root: c_int,
    pub y_root: c_int,
    pub state: c_uint,
    pub detail: c_uint,
    pub same_screen: c_int,
}

#[repr(C)]
pub struct XConfigureEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub event: Window,
    pub window: Window,
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
    pub border_width: c_int,
    pub above: Window,
    pub override_redirect: c_int,
}

#[repr(C)]
pub struct XClientMessageEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub message_type: Atom,
    pub format: c_int,
    pub data: [c_long; 5],
}

#[repr(C)]
pub struct XSelectionEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub requestor: Window,
    pub selection: Atom,
    pub target: Atom,
    pub property: Atom,
    pub time: Time,
}

#[repr(C)]
pub struct XSelectionRequestEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub owner: Window,
    pub requestor: Window,
    pub selection: Atom,
    pub target: Atom,
    pub property: Atom,
    pub time: Time,
}

/// C `struct tm`.
#[repr(C)]
pub struct Tm {
    pub sec: c_int,
    pub min: c_int,
    pub hour: c_int,
    pub mday: c_int,
    pub mon: c_int,
    pub year: c_int,
    pub wday: c_int,
    pub yday: c_int,
    pub isdst: c_int,
    pub gmtoff: c_long,
    pub zone: *const c_char,
}

#[repr(C)]
pub struct XClassHint {
    pub res_name: *mut c_char,
    pub res_class: *mut c_char,
}

#[repr(C)]
pub struct XRectangle {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XRenderColor {
    pub red: u16,
    pub green: u16,
    pub blue: u16,
    pub alpha: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XftColor {
    pub pixel: c_ulong,
    pub color: XRenderColor,
}

#[repr(C)]
pub struct XftFont {
    pub ascent: c_int,
    pub descent: c_int,
    pub height: c_int,
    pub max_advance_width: c_int,
    pub charset: *mut c_void,
    pub pattern: *mut c_void,
}

#[repr(C)]
#[derive(Default)]
pub struct XGlyphInfo {
    pub width: u16,
    pub height: u16,
    pub x: i16,
    pub y: i16,
    pub x_off: i16,
    pub y_off: i16,
}

#[repr(C)]
pub struct GError {
    pub domain: u32,
    pub code: c_int,
    pub message: *mut c_char,
}

#[repr(C)]
pub struct PollFd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}

pub const KeyPress: c_int = 2;
pub const ButtonPress: c_int = 4;
pub const ButtonRelease: c_int = 5;
pub const MotionNotify: c_int = 6;
pub const LeaveNotify: c_int = 8;
pub const FocusIn: c_int = 9;
pub const Expose: c_int = 12;
pub const ConfigureNotify: c_int = 22;
pub const SelectionClear: c_int = 29;
pub const SelectionRequest: c_int = 30;
pub const SelectionNotify: c_int = 31;
pub const ClientMessage: c_int = 33;

pub const KeyPressMask: c_long = 1 << 0;
pub const ButtonPressMask: c_long = 1 << 2;
pub const ButtonReleaseMask: c_long = 1 << 3;
pub const LeaveWindowMask: c_long = 1 << 5;
pub const PointerMotionMask: c_long = 1 << 6;
pub const ExposureMask: c_long = 1 << 15;
pub const StructureNotifyMask: c_long = 1 << 17;
pub const FocusChangeMask: c_long = 1 << 21;

pub const ShiftMask: c_uint = 1 << 0;
pub const ControlMask: c_uint = 1 << 2;
pub const Mod1Mask: c_uint = 1 << 3;

pub const ZPixmap: c_int = 2;
pub const PropModeReplace: c_int = 0;
pub const XA_PRIMARY: Atom = 1;
pub const XA_ATOM: Atom = 4;
pub const XA_STRING: Atom = 31;
pub const CurrentTime: Time = 0;
pub const XLookupChars: c_int = 2;
pub const XLookupBoth: c_int = 4;
pub const XIMPreeditNothing: c_long = 0x0008;
pub const XIMStatusNothing: c_long = 0x0400;

pub const XK_BackSpace: KeySym = 0xff08;
pub const XK_Tab: KeySym = 0xff09;
pub const XK_Return: KeySym = 0xff0d;
pub const XK_Escape: KeySym = 0xff1b;
pub const XK_Home: KeySym = 0xff50;
pub const XK_Left: KeySym = 0xff51;
pub const XK_Up: KeySym = 0xff52;
pub const XK_Right: KeySym = 0xff53;
pub const XK_Down: KeySym = 0xff54;
pub const XK_Page_Up: KeySym = 0xff55;
pub const XK_Page_Down: KeySym = 0xff56;
pub const AT_FDCWD: c_int = -100;
pub const IN_NONBLOCK: c_int = 0o4000;
pub const IN_CLOEXEC: c_int = 0o2000000;
pub const IN_CLOSE_WRITE: u32 = 0x8;
pub const IN_MOVED_FROM: u32 = 0x40;
pub const IN_MOVED_TO: u32 = 0x80;
pub const IN_CREATE: u32 = 0x100;
pub const IN_DELETE: u32 = 0x200;
pub const RENAME_NOREPLACE: c_uint = 1;
pub const XK_F6: KeySym = 0xffc3;
pub const XK_F7: KeySym = 0xffc4;
pub const XK_End: KeySym = 0xff57;
pub const XK_Insert: KeySym = 0xff63;
pub const XK_KP_Enter: KeySym = 0xff8d;
pub const XK_Delete: KeySym = 0xffff;

#[link(name = "libX11.so.6", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    pub fn XOpenDisplay(name: *const c_char) -> *mut Display;
    pub fn XDefaultScreen(d: *mut Display) -> c_int;
    pub fn XRootWindow(d: *mut Display, scr: c_int) -> Window;
    pub fn XDefaultVisual(d: *mut Display, scr: c_int) -> *mut Visual;
    pub fn XDefaultColormap(d: *mut Display, scr: c_int) -> Colormap;
    pub fn XDefaultDepth(d: *mut Display, scr: c_int) -> c_int;
    pub fn XCreateSimpleWindow(d: *mut Display, parent: Window, x: c_int, y: c_int, w: c_uint, h: c_uint,
                               border_width: c_uint, border: c_ulong, bg: c_ulong) -> Window;
    pub fn XSelectInput(d: *mut Display, w: Window, mask: c_long) -> c_int;
    pub fn XStoreName(d: *mut Display, w: Window, name: *const c_char) -> c_int;
    pub fn XSetClassHint(d: *mut Display, w: Window, hint: *mut XClassHint) -> c_int;
    pub fn XInternAtom(d: *mut Display, name: *const c_char, only_if_exists: c_int) -> Atom;
    pub fn XSetWMProtocols(d: *mut Display, w: Window, atoms: *mut Atom, n: c_int) -> c_int;
    pub fn XChangeProperty(d: *mut Display, w: Window, prop: Atom, type_: Atom, format: c_int, mode: c_int,
                           data: *const u8, n: c_int) -> c_int;
    pub fn XMapWindow(d: *mut Display, w: Window) -> c_int;
    pub fn XCreatePixmap(d: *mut Display, dr: Drawable, w: c_uint, h: c_uint, depth: c_uint) -> Pixmap;
    pub fn XFreePixmap(d: *mut Display, p: Pixmap) -> c_int;
    pub fn XCreateGC(d: *mut Display, dr: Drawable, mask: c_ulong, values: *mut c_void) -> GC;
    pub fn XSetForeground(d: *mut Display, gc: GC, pixel: c_ulong) -> c_int;
    pub fn XFillRectangle(d: *mut Display, dr: Drawable, gc: GC, x: c_int, y: c_int, w: c_uint, h: c_uint) -> c_int;
    pub fn XDrawRectangle(d: *mut Display, dr: Drawable, gc: GC, x: c_int, y: c_int, w: c_uint, h: c_uint) -> c_int;
    pub fn XDrawLine(d: *mut Display, dr: Drawable, gc: GC, x1: c_int, y1: c_int, x2: c_int, y2: c_int) -> c_int;
    pub fn XCopyArea(d: *mut Display, src: Drawable, dst: Drawable, gc: GC, sx: c_int, sy: c_int,
                     w: c_uint, h: c_uint, dx: c_int, dy: c_int) -> c_int;
    pub fn XCreateImage(d: *mut Display, v: *mut Visual, depth: c_uint, format: c_int, offset: c_int,
                        data: *mut c_char, w: c_uint, h: c_uint, pad: c_int, bpl: c_int) -> *mut XImage;
    pub fn XPutImage(d: *mut Display, dr: Drawable, gc: GC, img: *mut XImage, sx: c_int, sy: c_int,
                     dx: c_int, dy: c_int, w: c_uint, h: c_uint) -> c_int;
    pub fn XFree(p: *mut c_void) -> c_int;
    pub fn XPending(d: *mut Display) -> c_int;
    pub fn XEventsQueued(d: *mut Display, mode: c_int) -> c_int;
    pub fn XNextEvent(d: *mut Display, ev: *mut XEvent) -> c_int;
    pub fn XFilterEvent(ev: *mut XEvent, w: Window) -> c_int;
    pub fn XFlush(d: *mut Display) -> c_int;
    pub fn XConnectionNumber(d: *mut Display) -> c_int;
    pub fn XLookupString(ev: *mut XInputEvent, buf: *mut c_char, n: c_int, ks: *mut KeySym,
                         status: *mut c_void) -> c_int;
    pub fn XSetLocaleModifiers(m: *const c_char) -> *mut c_char;
    pub fn XOpenIM(d: *mut Display, db: *mut c_void, name: *mut c_char, class: *mut c_char) -> XIM;
    pub fn XCreateIC(im: XIM, ...) -> XIC;
    pub fn XSetICFocus(ic: XIC);
    pub fn Xutf8LookupString(ic: XIC, ev: *mut XInputEvent, buf: *mut c_char, n: c_int, ks: *mut KeySym,
                             status: *mut c_int) -> c_int;
    pub fn XSetSelectionOwner(d: *mut Display, sel: Atom, owner: Window, time: Time) -> c_int;
    pub fn XSendEvent(d: *mut Display, w: Window, propagate: c_int, mask: c_long, ev: *mut XEvent) -> c_int;
    pub fn XConvertSelection(d: *mut Display, sel: Atom, target: Atom, prop: Atom, req: Window,
                             time: Time) -> c_int;
    pub fn XGetWindowProperty(d: *mut Display, w: Window, prop: Atom, offset: c_long, len: c_long,
                              delete: c_int, req_type: Atom, type_: *mut Atom, format: *mut c_int,
                              nitems: *mut c_ulong, after: *mut c_ulong, data: *mut *mut u8) -> c_int;
}

#[link(name = "libXft.so.2", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    pub fn XftFontOpenName(d: *mut Display, scr: c_int, name: *const c_char) -> *mut XftFont;
    pub fn XftDrawCreate(d: *mut Display, dr: Drawable, v: *mut Visual, cmap: Colormap) -> *mut XftDraw;
    pub fn XftDrawChange(draw: *mut XftDraw, dr: Drawable);
    pub fn XftColorAllocValue(d: *mut Display, v: *mut Visual, cmap: Colormap, c: *const XRenderColor,
                              out: *mut XftColor) -> c_int;
    pub fn XftDrawStringUtf8(draw: *mut XftDraw, c: *const XftColor, f: *mut XftFont, x: c_int, y: c_int,
                             s: *const u8, len: c_int);
    pub fn XftTextExtentsUtf8(d: *mut Display, f: *mut XftFont, s: *const u8, len: c_int, ext: *mut XGlyphInfo);
    pub fn XftDrawSetClipRectangles(draw: *mut XftDraw, x: c_int, y: c_int, r: *const XRectangle,
                                    n: c_int) -> c_int;
    pub fn XftDrawSetClip(draw: *mut XftDraw, region: *mut c_void) -> c_int;
}

#[link(name = "libgdk_pixbuf-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    pub fn gdk_pixbuf_new_from_file(path: *const c_char, err: *mut *mut GError) -> *mut GdkPixbuf;
    pub fn gdk_pixbuf_new_from_file_at_scale(path: *const c_char, w: c_int, h: c_int, keep_aspect: c_int,
                                             err: *mut *mut GError) -> *mut GdkPixbuf;
    pub fn gdk_pixbuf_get_file_info(path: *const c_char, w: *mut c_int, h: *mut c_int) -> *mut c_void;
    pub fn gdk_pixbuf_get_option(pb: *mut GdkPixbuf, key: *const c_char) -> *const c_char;
    pub fn gdk_pixbuf_apply_embedded_orientation(pb: *mut GdkPixbuf) -> *mut GdkPixbuf;
    pub fn gdk_pixbuf_savev(pb: *mut GdkPixbuf, path: *const c_char, type_: *const c_char,
                            keys: *mut *mut c_char, values: *mut *mut c_char, err: *mut *mut GError) -> c_int;
    pub fn gdk_pixbuf_scale_simple(pb: *mut GdkPixbuf, w: c_int, h: c_int, interp: c_int) -> *mut GdkPixbuf;
    pub fn gdk_pixbuf_new_from_data(data: *const u8, colorspace: c_int, has_alpha: c_int, bits: c_int,
                                    w: c_int, h: c_int, rowstride: c_int, destroy: *const c_void,
                                    destroy_data: *mut c_void) -> *mut GdkPixbuf;
    pub fn gdk_pixbuf_get_width(pb: *mut GdkPixbuf) -> c_int;
    pub fn gdk_pixbuf_get_height(pb: *mut GdkPixbuf) -> c_int;
    pub fn gdk_pixbuf_get_rowstride(pb: *mut GdkPixbuf) -> c_int;
    pub fn gdk_pixbuf_get_n_channels(pb: *mut GdkPixbuf) -> c_int;
    pub fn gdk_pixbuf_get_has_alpha(pb: *mut GdkPixbuf) -> c_int;
    pub fn gdk_pixbuf_get_pixels(pb: *mut GdkPixbuf) -> *mut u8;
}

#[link(name = "libgobject-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    pub fn g_object_unref(o: *mut c_void);
}

#[link(name = "libglib-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    pub fn g_error_free(e: *mut GError);
}

#[repr(C)]
pub struct TjScalingFactor {
    pub num: c_int,
    pub denom: c_int,
}

pub const TJPF_RGB: c_int = 0;
pub const TJERR_WARNING: c_int = 0;

#[link(name = "libturbojpeg.so.0", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    pub fn tjInitDecompress() -> *mut c_void;
    pub fn tjDecompressHeader3(h: *mut c_void, buf: *const u8, size: c_ulong, w: *mut c_int, ht: *mut c_int,
                               subsamp: *mut c_int, colorspace: *mut c_int) -> c_int;
    pub fn tjGetScalingFactors(n: *mut c_int) -> *mut TjScalingFactor;
    pub fn tjDecompress2(h: *mut c_void, buf: *const u8, size: c_ulong, dst: *mut u8, w: c_int, pitch: c_int,
                         ht: c_int, pixel_format: c_int, flags: c_int) -> c_int;
    pub fn tjGetErrorCode(h: *mut c_void) -> c_int;
    pub fn tjDestroy(h: *mut c_void) -> c_int;
}

pub const GDK_INTERP_BILINEAR: c_int = 2;

pub const LC_CTYPE: c_int = 0;
pub const SIGCHLD: c_int = 17;
pub const SIG_IGN: usize = 1;
pub const POLLIN: i16 = 1;

extern "C" {
    pub fn setlocale(cat: c_int, locale: *const c_char) -> *mut c_char;
    pub fn signal(sig: c_int, handler: usize) -> usize;
    pub fn setsid() -> c_int;
    pub fn getuid() -> c_uint;
    pub fn inotify_init1(flags: c_int) -> c_int;
    pub fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    pub fn inotify_rm_watch(fd: c_int, wd: c_int) -> c_int;
    pub fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
    pub fn renameat2(olddirfd: c_int, old: *const c_char, newdirfd: c_int, new: *const c_char,
                     flags: c_uint) -> c_int;
    pub fn poll(fds: *mut PollFd, n: c_ulong, timeout: c_int) -> c_int;
}
