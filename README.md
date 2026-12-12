# picman

A small, fast, read-only picture browser for X11, written in Rust with no
crates: it talks to Xlib, Xft, libturbojpeg and gdk-pixbuf directly.

The window is a path box on top and a grid of thumbnails below. Enter or
double-click opens a folder, or opens a picture in
[feh](https://feh.finalrewind.org/) with the rest of its folder, so feh can
page through them. Nothing in picman moves, renames or deletes files; the only
thing it writes is thumbnails.

## Thumbnails

picman uses the shared
[freedesktop thumbnail cache](https://specifications.freedesktop.org/thumbnail-spec/latest/)
in `~/.cache/thumbnails`, the same one file managers and image viewers use. A
thumbnail is reused while the picture's modification time matches; otherwise
it is made again.

Missing thumbnails are made when a folder is opened, visible ones first, on
two threads per core. Sizes 128 (`normal`) and 256 (`large`) are saved to the
cache; 512 and 1024 are made in memory only, to keep the cache small.

For a JPEG, picman uses the EXIF preview when it is big enough, and otherwise
decodes at a reduced scale with libturbojpeg, which makes large photo folders
quick.

To fill the cache ahead of time, for a whole tree:

    picman --thumbs ~/Pictures

This writes the 128 and 256 px thumbnails of every picture below the given
folders and runs only as long as the command does: there is no daemon.

## Usage

    picman [-name INSTANCE] [-size 128|256|512|1024] [DIR]
    picman --thumbs DIR...

`DIR` defaults to the current folder. A picture path opens its folder with
the picture selected. `-name` sets the X instance name.

## Keys

In the grid:

| Key | Action |
|---|---|
| Arrows, PgUp, PgDn, Home, End | move the selection |
| Enter, double-click | open the folder, or the picture in feh |
| Backspace, Alt+Up | parent folder |
| Alt+Left, Alt+Right | back and forward in history |
| typing | jump to the first name starting with the typed text; typing the same letter again cycles through matches; Backspace edits, Esc cancels, 30 s idle ends it |
| `/`, `~` | start typing a path |
| Ctrl+L | edit the path box |
| Ctrl+`=` / Ctrl+`+`, Ctrl+`-` / Ctrl+`_` | larger and smaller thumbnails |
| wheel, scrollbar drag | scroll |

In the path box:

| Key | Action |
|---|---|
| Enter | go to the path |
| Esc, Down | back to the grid |
| Tab | complete a folder name |
| Ctrl+A, Ctrl+E | start, end of line |
| Ctrl+U, Ctrl+W | delete to start, delete the last path part |
| Ctrl+V, Shift+Insert, middle-click | paste |

## Building

It links the runtime libraries by their sonames, so no `-dev` packages are
needed: libX11, libXft, libturbojpeg and gdk-pixbuf-2.0 (all present on a
usual desktop), plus feh at run time.

    cargo build --release

The binary is `target/release/picman`. Pictures in HEIC/HEIF, AVIF or WebP
show if gdk-pixbuf has a loader for them (e.g. `heif-gdk-pixbuf`,
`webp-pixbuf-loader`).

## License

GPL-3.0-only. See [LICENSE](LICENSE).
