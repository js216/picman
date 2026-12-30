# picman

A small, fast picture browser for X11, written in Rust with no
crates: it talks to Xlib, Xft, libturbojpeg and gdk-pixbuf directly.

The window is a path box on top and a grid of thumbnails below, each
named in up to two lines. Buttons at the right of the path box sort the folder:
**A** by name (case-insensitive, with runs of digits compared by value, so
`img2` comes before `img10`), **D** by modification date, and **Asc**/**Desc**
switches the order. Folders always come before files. Enter or
double-click opens a folder, or opens a picture in
[feh](https://feh.finalrewind.org/) with the rest of its folder, so feh can
page through them.

Ctrl+C or Ctrl+X puts the selected files and folders on the clipboard, and
Ctrl+V in another picman window copies or moves it there. Del moves the
selection to the trash after you confirm. F7 makes a folder and F6 renames
the item under the cursor; neither replaces an existing name. picman has no
permanent delete.

## Copy and move

The clipboard uses the format file managers share
(`x-special/gnome-copied-files`), so pasting also works to and from file
managers such as Nautilus, Caja or Thunar.

- A paste never replaces a file without asking. For each file that already
  exists, picman shows both sizes and which one is newer, and waits for
  `y` (replace), `n` (skip), `a` (replace this and the rest) or Esc (cancel
  the paste).
- Folders are never replaced or merged: a folder whose name already exists
  is left out of the paste, with a message.
- Files are written under a temporary name and renamed into place, so a
  half-written copy never takes a file's name, and a file that appears while
  the paste runs is not replaced.
- A move within one file system is a rename. Across file systems it is a
  copy followed by removing the source, once the copy has succeeded.
- Copies keep the modification time, so photos keep their dates.
- A window watches its folder (inotify) and lists it again as soon as it
  changes, whether from a paste in another window or from any other program.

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
| Arrows, PgUp, PgDn, Home, End | move the cursor |
| Shift + those keys | select from where the selection started |
| click, Shift+click, Ctrl+click | select one item, a range, add or remove one |
| drag | select the items the rectangle touches (scrolls at the edges); with Shift or Ctrl, add them |
| Ctrl+A, Esc | select all, clear the selection |
| Enter, double-click | open the folder, or the picture in feh |
| Backspace, Alt+Up | parent folder |
| Alt+Left, Alt+Right | back and forward in history |
| typing | jump to the first name starting with the typed text; typing the same letter again cycles through matches; Backspace edits, Esc cancels, 30 s idle ends it |
| `/`, `~` | start typing a path |
| Ctrl+C, Ctrl+X | copy, cut the selected files and folders |
| Ctrl+V | paste into this folder |
| Del | move the selection to the trash, after `y` |
| F7 | make a folder: type its name, Enter (Esc cancels) |
| F6 | rename the cursor item: edit the name, Enter (Esc cancels) |
| Ctrl+L | edit the path box |
| Ctrl+`=` / Ctrl+`+`, Ctrl+`-` / Ctrl+`_` | larger and smaller thumbnails |
| wheel, scrollbar drag | scroll |
| pointing at an item | show its full path in the path box, the name in blue |

In the path box:

| Key | Action |
|---|---|
| Enter | go to the path |
| Esc, Down | back to the grid |
| Tab | complete a folder name |
| Ctrl+A, Ctrl+E | start, end of line |
| Ctrl+U, Ctrl+W | delete to start, delete the last path part |
| Ctrl+V, Shift+Insert, middle-click | paste |

## Trash

Del moves the selected files and folders to the
[freedesktop.org trash](https://specifications.freedesktop.org/trash-spec/latest/),
the one file managers, `gio trash` and trash-cli use, so they can be
restored from any of those.

- The top bar asks, for example, "Move 3 files (a.jpg, b.jpg, c.jpg) to the
  trash?". Only `y` goes ahead; any other key or a click cancels.
- Files under the home trash's file system go to `~/.local/share/Trash`
  (or `$XDG_DATA_HOME/Trash`). Files on another disk go to that disk's own
  trash, `.Trash/$UID` or `.Trash-$UID` at its top. A file is only ever
  renamed into a trash, never copied, so if a disk has no usable trash the
  file stays where it is and picman says so.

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
