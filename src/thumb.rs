//! Thumbnails in the freedesktop.org cache (~/.cache/thumbnails/<size>/).
//!
//! A thumbnail is named MD5(file URI).png and carries the source file's URI
//! and mtime in PNG text chunks; it is valid while the stored mtime matches.
//! Missing or stale thumbnails are generated and written back to the cache,
//! so other programs using the same cache share them. JPEGs are decoded with
//! libturbojpeg at a reduced DCT scale, which is several times faster than a
//! full decode; everything else goes through gdk-pixbuf.

use crate::ffi::*;
use std::ffi::{c_char, c_void, CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// The freedesktop.org thumbnail sizes and their cache directory names.
pub const SIZES: [(i32, &str); 4] = [(128, "normal"), (256, "large"), (512, "x-large"), (1024, "xx-large")];

/// Sizes SIZES[..STORED] are written to the cache; larger ones are made
/// from the picture when shown and kept only in memory, since they would
/// take far more disk space than the small ones.
pub const STORED: usize = 2;

/// Decoded thumbnail as 0x00RRGGBB pixels, alpha already blended over `bg`.
pub struct Thumb {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

pub const IMAGE_EXT: &[&str] = &[
    "jpg", "jpeg", "jpe", "png", "gif", "webp", "bmp", "tif", "tiff", "tga", "ppm", "pgm", "pbm", "pnm",
    "xpm", "ico", "svg", "heic", "heif", "avif",
];

pub fn is_image(name: &[u8]) -> bool {
    match name.iter().rposition(|&b| b == b'.') {
        Some(i) => {
            let ext = String::from_utf8_lossy(&name[i + 1..]).to_ascii_lowercase();
            IMAGE_EXT.contains(&ext.as_str())
        }
        None => false,
    }
}

fn cache_dir(si: usize) -> PathBuf {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        let base = match std::env::var_os("XDG_CACHE_HOME") {
            Some(d) if !d.is_empty() => PathBuf::from(d),
            _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"),
        };
        base.join("thumbnails")
    })
    .join(SIZES[si].1)
}

/// The file:// URI with the escaping of GLib's g_filename_to_uri, which is
/// what the cache's MD5 names are computed from.
pub fn uri_of(path: &Path) -> String {
    let mut s = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/!$&'()*+,;=:@".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{:02X}", b));
        }
    }
    s
}

fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6,
        10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32).collect();
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = chunk.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, v) in [a0, b0, c0, d0].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

fn cpath(p: &Path) -> CString {
    CString::new(p.as_os_str().as_bytes()).unwrap_or_default()
}

unsafe fn free_err(e: *mut GError) {
    if !e.is_null() {
        g_error_free(e);
    }
}

/// Converts to `Thumb`, shrinking anything larger than `size`: some programs
/// store oversized thumbnails, e.g. 256 px ones in the 128 px directory.
unsafe fn to_thumb(pb: *mut GdkPixbuf, size: i32, bg: u32) -> Thumb {
    let (w, h) = (gdk_pixbuf_get_width(pb), gdk_pixbuf_get_height(pb));
    if w > size || h > size {
        let (tw, th) = fit(w, h, size);
        let small = gdk_pixbuf_scale_simple(pb, tw, th, GDK_INTERP_BILINEAR);
        if !small.is_null() {
            let t = to_thumb(small, size, bg);
            g_object_unref(small);
            return t;
        }
    }
    let w = gdk_pixbuf_get_width(pb);
    let h = gdk_pixbuf_get_height(pb);
    let rs = gdk_pixbuf_get_rowstride(pb) as usize;
    let nc = gdk_pixbuf_get_n_channels(pb) as usize;
    let alpha = gdk_pixbuf_get_has_alpha(pb) != 0;
    let p = gdk_pixbuf_get_pixels(pb);
    let (br, bgg, bb) = ((bg >> 16) & 255, (bg >> 8) & 255, bg & 255);
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h as usize {
        let row = p.add(y * rs);
        for x in 0..w as usize {
            let q = row.add(x * nc);
            let (mut r, mut g, mut b) = (*q as u32, *q.add(1) as u32, *q.add(2) as u32);
            if alpha {
                let a = *q.add(3) as u32;
                r = (r * a + br * (255 - a)) / 255;
                g = (g * a + bgg * (255 - a)) / 255;
                b = (b * a + bb * (255 - a)) / 255;
            }
            px.push(r << 16 | g << 8 | b);
        }
    }
    Thumb { w, h, px }
}

/// Dimensions of a w×h picture shrunk to fit in size×size, never enlarged.
fn fit(w: i32, h: i32, size: i32) -> (i32, i32) {
    if w <= size && h <= size {
        return (w, h);
    }
    let k = size as f64 / w.max(h) as f64;
    (((w as f64 * k).round() as i32).max(1), ((h as f64 * k).round() as i32).max(1))
}

/// Area-average downscale of packed RGB.
fn box_scale(src: &[u8], sw: usize, sh: usize, tw: usize, th: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(tw * th * 3);
    for ty in 0..th {
        let y0 = ty * sh / th;
        let y1 = ((ty + 1) * sh / th).max(y0 + 1);
        for tx in 0..tw {
            let x0 = tx * sw / tw;
            let x1 = ((tx + 1) * sw / tw).max(x0 + 1);
            let mut acc = [0u32; 3];
            for y in y0..y1 {
                let row = &src[(y * sw + x0) * 3..(y * sw + x1) * 3];
                for p in row.chunks_exact(3) {
                    acc[0] += p[0] as u32;
                    acc[1] += p[1] as u32;
                    acc[2] += p[2] as u32;
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            out.extend_from_slice(&[(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8]);
        }
    }
    out
}

/// What the EXIF block of a JPEG says: orientation (1..=8) and the byte
/// range of the embedded preview JPEG, if any.
struct Exif {
    orientation: u16,
    preview: Option<std::ops::Range<usize>>,
}

fn exif(b: &[u8]) -> Exif {
    let none = Exif { orientation: 1, preview: None };
    if b.len() < 4 || b[0] != 0xff || b[1] != 0xd8 {
        return none;
    }
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xff {
            return none;
        }
        let m = b[i + 1];
        if m == 0xff {
            i += 1;
            continue;
        }
        if m == 0x01 || (0xd0..=0xd8).contains(&m) {
            i += 2;
            continue;
        }
        if m == 0xda || m == 0xd9 {
            return none;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        let seg = &b[(i + 4).min(b.len())..(i + 2 + len).min(b.len())];
        if m == 0xe1 && seg.starts_with(b"Exif\0\0") {
            let base = i + 4 + 6;
            let t = &seg[6..];
            return Exif {
                orientation: tiff_orientation(t).unwrap_or(1),
                preview: tiff_preview(t).map(|r| r.start + base..r.end + base),
            };
        }
        i += 2 + len;
    }
    none
}

/// Byte order and readers for a TIFF block.
fn tiff_readers(t: &[u8]) -> Option<(impl Fn(usize) -> Option<u16> + '_, impl Fn(usize) -> Option<u32> + '_)> {
    let le = t.get(..2)? == b"II";
    let r16 = move |o: usize| t.get(o..o + 2).map(|s| if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) });
    let r32 = move |o: usize| t.get(o..o + 4).map(|s| {
        let a = [s[0], s[1], s[2], s[3]];
        if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) }
    });
    Some((r16, r32))
}

/// Range within the TIFF block of the preview JPEG described by IFD1.
fn tiff_preview(t: &[u8]) -> Option<std::ops::Range<usize>> {
    let (r16, r32) = tiff_readers(t)?;
    let ifd0 = r32(4)? as usize;
    let ifd1 = r32(ifd0 + 2 + 12 * r16(ifd0)? as usize)? as usize;
    if ifd1 == 0 {
        return None;
    }
    let (mut off, mut len) = (None, None);
    for k in 0..r16(ifd1)? as usize {
        let e = ifd1 + 2 + 12 * k;
        match r16(e)? {
            0x0201 => off = r32(e + 8),
            0x0202 => len = r32(e + 8),
            _ => {}
        }
    }
    let (off, len) = (off? as usize, len? as usize);
    (len > 0 && off + len <= t.len()).then_some(off..off + len)
}

fn tiff_orientation(t: &[u8]) -> Option<u16> {
    let (r16, r32) = tiff_readers(t)?;
    let ifd = r32(4)? as usize;
    for k in 0..r16(ifd)? as usize {
        let e = ifd + 2 + 12 * k;
        if r16(e)? == 0x0112 {
            let o = r16(e + 8)?;
            return (1..=8).contains(&o).then_some(o);
        }
    }
    None
}

/// Applies an EXIF orientation to packed RGB, returning the upright picture.
fn orient(src: Vec<u8>, w: usize, h: usize, o: u16) -> (usize, usize, Vec<u8>) {
    if o <= 1 {
        return (w, h, src);
    }
    let (dw, dh) = if o >= 5 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; w * h * 3];
    for dy in 0..dh {
        for dx in 0..dw {
            let (sx, sy) = match o {
                2 => (w - 1 - dx, dy),
                3 => (w - 1 - dx, h - 1 - dy),
                4 => (dx, h - 1 - dy),
                5 => (dy, dx),
                6 => (dy, h - 1 - dx),
                7 => (w - 1 - dy, h - 1 - dx),
                _ => (w - 1 - dy, dx),
            };
            let s = (sy * w + sx) * 3;
            let d = (dy * dw + dx) * 3;
            out[d..d + 3].copy_from_slice(&src[s..s + 3]);
        }
    }
    (dw, dh, out)
}

/// Width and height from a JPEG's header, which `buf` must contain.
unsafe fn jpeg_dims(tj: *mut c_void, buf: &[u8]) -> Option<(i32, i32)> {
    let (mut w, mut h, mut sub, mut cs) = (0, 0, 0, 0);
    let r = tjDecompressHeader3(tj, buf.as_ptr(), buf.len() as _, &mut w, &mut h, &mut sub, &mut cs);
    (r == 0 && w > 0 && h > 0).then_some((w, h))
}

/// Decodes a JPEG at the smallest DCT scale that still covers `need` px on
/// its long side. Packed RGB with its dimensions.
unsafe fn jpeg_decode(tj: *mut c_void, buf: &[u8], need: i32) -> Option<(i32, i32, Vec<u8>)> {
    let (w, h) = jpeg_dims(tj, buf)?;
    let need = need.min(w.max(h));
    let mut n = 0;
    let sfs = tjGetScalingFactors(&mut n);
    let (mut sw, mut sh) = (w, h);
    if !sfs.is_null() {
        for f in std::slice::from_raw_parts(sfs, n.max(0) as usize) {
            let fw = (w * f.num + f.denom - 1) / f.denom;
            let fh = (h * f.num + f.denom - 1) / f.denom;
            if fw.max(fh) >= need && fw < sw {
                (sw, sh) = (fw, fh);
            }
        }
    }
    let mut px = vec![0u8; (sw * sh * 3) as usize];
    let r = tjDecompress2(tj, buf.as_ptr(), buf.len() as _, px.as_mut_ptr(), sw, 0, sh, TJPF_RGB, 0);
    (r == 0 || tjGetErrorCode(tj) == TJERR_WARNING).then_some((sw, sh, px))
}

/// How much of a JPEG is read first: enough for the EXIF block, which holds
/// the embedded preview, and the main image's header.
const JPEG_HEAD: u64 = 256 << 10;

/// Thumbnail of a JPEG as packed RGB, upright and fitting size×size. Uses
/// the embedded EXIF preview when it is large enough and has the photo's
/// proportions (so it carries no letterbox bars); otherwise decodes the
/// whole file with libturbojpeg at a reduced DCT scale.
fn jpeg_thumb(path: &Path, size: i32) -> Option<(usize, usize, Vec<u8>)> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    (&mut f).take(JPEG_HEAD).read_to_end(&mut buf).ok()?;
    let ex = exif(&buf);
    unsafe {
        let tj = tjInitDecompress();
        if tj.is_null() {
            return None;
        }
        let mut got = None;
        if let (Some(r), Some((w, h))) = (ex.preview.clone(), jpeg_dims(tj, &buf)) {
            if let Some((pw, ph)) = jpeg_dims(tj, &buf[r.clone()]) {
                let same_shape = ((pw as f64 / ph as f64) - (w as f64 / h as f64)).abs() < 0.02;
                if same_shape && pw.max(ph) >= size {
                    got = jpeg_decode(tj, &buf[r], size);
                }
            }
        }
        if got.is_none() {
            if buf.len() as u64 == JPEG_HEAD {
                f.read_to_end(&mut buf).ok();
            }
            got = jpeg_decode(tj, &buf, size);
        }
        tjDestroy(tj);
        let (sw, sh, px) = got?;
        let (tw, th) = fit(sw, sh, size);
        let small = if (tw, th) == (sw, sh) { px } else { box_scale(&px, sw as usize, sh as usize, tw as usize, th as usize) };
        Some(orient(small, tw as usize, th as usize, ex.orientation))
    }
}

fn is_jpeg(path: &Path) -> bool {
    matches!(path.extension().map(|e| e.to_ascii_lowercase()), Some(e) if e == "jpg" || e == "jpeg" || e == "jpe")
}

static TMP_SEQ: AtomicUsize = AtomicUsize::new(0);

/// An upright decoded picture. `_rgb` owns the pixels when the pixbuf was
/// made with gdk_pixbuf_new_from_data, so it must live as long as `pb`.
struct Pix {
    pb: *mut GdkPixbuf,
    _rgb: Vec<u8>,
}

impl Drop for Pix {
    fn drop(&mut self) {
        unsafe { g_object_unref(self.pb) };
    }
}

/// Decodes `path` upright, fitting size×size and never enlarged.
fn decode(path: &Path, size: i32) -> Option<Pix> {
    unsafe {
        if is_jpeg(path) {
            if let Some((w, h, rgb)) = jpeg_thumb(path, size) {
                let pb = gdk_pixbuf_new_from_data(rgb.as_ptr(), 0, 0, 8, w as i32, h as i32, (w * 3) as i32,
                                                  std::ptr::null(), null_mut());
                if !pb.is_null() {
                    return Some(Pix { pb, _rgb: rgb });
                }
            }
        }
        let pc = cpath(path);
        let (mut w, mut h) = (0, 0);
        let fmt = gdk_pixbuf_get_file_info(pc.as_ptr(), &mut w, &mut h);
        let mut err = null_mut();
        let raw = if !fmt.is_null() && w > 0 && w <= size && h <= size {
            gdk_pixbuf_new_from_file(pc.as_ptr(), &mut err)
        } else {
            gdk_pixbuf_new_from_file_at_scale(pc.as_ptr(), size, size, 1, &mut err)
        };
        if raw.is_null() {
            free_err(err);
            return None;
        }
        let pb = gdk_pixbuf_apply_embedded_orientation(raw);
        g_object_unref(raw);
        (!pb.is_null()).then(|| Pix { pb, _rgb: Vec::new() })
    }
}

/// Cache file for `uri` at size SIZES[si].
pub fn cache_file(uri: &str, si: usize) -> PathBuf {
    let hex: String = md5(uri.as_bytes()).iter().map(|b| format!("{:02x}", b)).collect();
    cache_dir(si).join(format!("{hex}.png"))
}

/// Writes `pb` to the cache file `tp` with the spec's URI and MTime chunks,
/// through a temporary file so readers never see a partial thumbnail.
unsafe fn save(pb: *mut GdkPixbuf, tp: &Path, uri: &str, mtime: &str) {
    if let Some(dir) = tp.parent() {
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir);
    }
    let tmp = tp.with_extension(format!(
        "png.picman-{}-{}",
        std::process::id(),
        TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let curi = CString::new(uri).unwrap_or_default();
    let cmtime = CString::new(mtime).unwrap_or_default();
    let mut keys = [c"tEXt::Thumb::URI".as_ptr() as *mut c_char,
                    c"tEXt::Thumb::MTime".as_ptr() as *mut c_char, null_mut()];
    let mut vals = [curi.as_ptr() as *mut c_char, cmtime.as_ptr() as *mut c_char, null_mut()];
    let mut err = null_mut();
    let ok = gdk_pixbuf_savev(pb, cpath(&tmp).as_ptr(), c"png".as_ptr(), keys.as_mut_ptr(),
                              vals.as_mut_ptr(), &mut err);
    free_err(err);
    if ok != 0 {
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        let _ = std::fs::rename(&tmp, tp);
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// The Thumb::MTime text chunk of a cached PNG, read from the chunks before
/// the image data without decoding the picture.
fn cached_mtime(tp: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(tp).ok()?;
    let mut sig = [0u8; 8];
    f.read_exact(&mut sig).ok()?;
    if &sig != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    loop {
        let mut hdr = [0u8; 8];
        f.read_exact(&mut hdr).ok()?;
        let len = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        match &hdr[4..8] {
            b"IDAT" | b"IEND" => return None,
            b"tEXt" if len < 4096 => {
                let mut data = vec![0u8; len];
                f.read_exact(&mut data).ok()?;
                if let Some(v) = data.strip_prefix(b"Thumb::MTime\0") {
                    return Some(String::from_utf8_lossy(v).into_owned());
                }
                f.seek(SeekFrom::Current(4)).ok()?;
            }
            _ => {
                f.seek(SeekFrom::Current(len as i64 + 4)).ok()?;
            }
        }
    }
}

/// Thumbnail of at most SIZES[si] px for `path`: from the cache if fresh,
/// otherwise generated, and stored in the cache when si < STORED. None if
/// the picture cannot be decoded.
pub fn thumbnail(path: &Path, si: usize, bg: u32) -> Option<Thumb> {
    let size = SIZES[si].0;
    let mtime = std::fs::metadata(path).ok()?.mtime().to_string();
    let uri = uri_of(path);
    let tp = cache_file(&uri, si);
    unsafe {
        let mut err = null_mut();
        let pb = gdk_pixbuf_new_from_file(cpath(&tp).as_ptr(), &mut err);
        if !pb.is_null() {
            let o = gdk_pixbuf_get_option(pb, c"tEXt::Thumb::MTime".as_ptr());
            if !o.is_null() && CStr::from_ptr(o).to_bytes() == mtime.as_bytes() {
                let t = to_thumb(pb, size, bg);
                g_object_unref(pb);
                return Some(t);
            }
            g_object_unref(pb);
        }
        free_err(err);
        let pix = decode(path, size)?;
        if si < STORED {
            save(pix.pb, &tp, &uri, &mtime);
        }
        Some(to_thumb(pix.pb, size, bg))
    }
}

/// Fills in every missing or stale stored size of `path`'s thumbnail. The picture
/// is decoded once, at the largest size needed, and shrunk for the others.
/// Returns how many sizes were written, or None if it cannot be decoded.
fn generate_all(path: &Path) -> Option<usize> {
    let mtime = std::fs::metadata(path).ok()?.mtime().to_string();
    let uri = uri_of(path);
    let missing: Vec<usize> = (0..STORED)
        .filter(|&si| cached_mtime(&cache_file(&uri, si)).as_deref() != Some(mtime.as_str()))
        .collect();
    let Some(&largest) = missing.last() else { return Some(0) };
    let pix = decode(path, SIZES[largest].0)?;
    unsafe {
        let (w, h) = (gdk_pixbuf_get_width(pix.pb), gdk_pixbuf_get_height(pix.pb));
        for &si in &missing {
            let (tw, th) = fit(w, h, SIZES[si].0);
            let tp = cache_file(&uri, si);
            if (tw, th) == (w, h) {
                save(pix.pb, &tp, &uri, &mtime);
            } else {
                let small = gdk_pixbuf_scale_simple(pix.pb, tw, th, GDK_INTERP_BILINEAR);
                if !small.is_null() {
                    save(small, &tp, &uri, &mtime);
                    g_object_unref(small);
                }
            }
        }
    }
    Some(missing.len())
}

/// `picman --thumbs DIR...`: fills in missing or stale thumbnails of the
/// stored sizes for every picture under the given directories, recursively,
/// skipping hidden entries.
pub fn pregenerate(roots: &[String]) {
    let start = std::time::Instant::now();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let name = e.file_name();
            if name.as_bytes().starts_with(b".") {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                walk(&e.path(), out);
            } else if is_image(name.as_bytes()) {
                out.push(e.path());
            }
        }
    }
    let mut paths = Vec::new();
    for r in roots {
        match std::fs::canonicalize(r) {
            Ok(p) => walk(&p, &mut paths),
            Err(e) => eprintln!("{r}: {e}"),
        }
    }
    let total = paths.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let written = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let n = crate::worker_count();
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= total {
                    break;
                }
                match generate_all(&paths[i]) {
                    Some(k) => {
                        written.fetch_add(k, Ordering::Relaxed);
                    }
                    None => {
                        failed.fetch_add(1, Ordering::Relaxed);
                        eprintln!("\rcannot read {}", paths[i].display());
                    }
                }
                let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                if d % 50 == 0 || d == total {
                    eprint!("\r{d}/{total}");
                }
            });
        }
    });
    eprintln!("\r{total} pictures, {} thumbnails written, {} unreadable, {:.0} s",
              written.load(Ordering::Relaxed), failed.load(Ordering::Relaxed), start.elapsed().as_secs_f64());
}
