# Stage 6c: Pictures, video, audio, YouTube and Files — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Drop, paste or pick pictures, videos and audio into a page, play audio in place, show YouTube links as cards, and manage the board's files.

**Architecture:** Media is stored as Obsidian-style Markdown (`![[file.png]]`, or a bare YouTube link) and modelled as two new block kinds in `kanban-core`. A new `media.rs` in the app does all slow work (copying, decoding, thumbnails) as plain blocking functions, run off the UI thread. Pages read a small cache keyed by file path, so nothing touches the disk while drawing.

**Tech Stack:** Rust, iced =0.14.0, `image` (already used), `rodio` 0.23.0 (new), `clipboard-win` 5.5 (already in the build through iced; now used directly), Windows' own `curl.exe` and `ShellExecuteW`.

**Spec:** `docs/superpowers/specs/2026-12-11-kanban-design.md` §5.3, §6.2, §6.5, §7.4, §12, §13 (5, 13, 14)

## Global Constraints

- `iced = "=0.14.0"`; no web tech; edition 2024, rust-version 1.91.
- New dependency lines, exactly: `rodio = { version = "0.23.0", default-features = false, features = ["playback", "wav", "mp3", "vorbis", "flac"] }` and, under `[target.'cfg(windows)'.dependencies]`, `clipboard-win = { version = "5.5.0", features = ["std"] }`. Nothing else.
- Files live in `<board>/attachments/`. Thumbnails live in `<board>/attachments/.thumbs/`. Doc media is capped at 200 MB.
- Fetching a YouTube thumbnail is the only network access the app makes. Tests never use the network.
- Never crash on a bad file. Refuse it with a clear message and leave nothing behind.
- Untouched parts of a page stay byte-identical on save.
- Removing a file acts at once and shows an Undo toast. No confirm dialog.
- `cargo test --workspace` passes and `cargo clippy --workspace --all-targets -- -D warnings` is clean at every commit. Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## What the spike showed (binding)

Checked on 2026-12-12 with throwaway code, on this machine:

- `rodio::Decoder::try_from(File)` opens WAV, MP3, OGG and FLAC in under 10 ms and gives `total_duration()`. Garbage and a renamed JPG return an error.
- **Never call `Player::try_seek`.** On a 2-hour MP3 without a length header, jumping past its claimed length and then back hung the calling thread for good. Instead, open a new `Decoder`, call `try_seek` on *it* (at most 16 ms in a 2-hour file), and append it to a new `Player`. `get_pos()` then counts from 0, so add the start position.
- **Keep the target at or below `total - 0.1 s`.** Past the claimed end, the clip sits silent and never reports that it finished.
- When a clip ends, `player.empty()` becomes true. Playing it again needs a new player.
- A clipboard picture is a DIB: format 8, a BMP without its file header. `BmpDecoder::new_without_file_header` reads it.
- `DynamicImage::thumbnail` also **enlarges**, so only call it on pictures over the limit. A 12000×9000 JPG takes about 0.45 s to load in a release build.
- `curl.exe` fetched a 17 KB `mqdefault.jpg`, and returns exit code 22 for a video that doesn't exist.

## Review Focus

1. A page names a file that isn't there (Claude wrote it, or it was removed) → a card says so, and the media appears once the file does. *(Task 4)*
2. `![[..\other\x.mp4]]`, `![[C:\x.mp4]]` or `![[CON.png]]` in a page → kept as written; never opened or read. *(Task 1)*
3. Dragging the seek bar to the very end, or a clip with a wrong length → never freezes; the player goes back to its start. *(Task 5)*
4. Switching page or board while a big file is still copying → the file is kept in Files and isn't added to the wrong page. *(Task 4)*
5. Copying from Excel or Word puts text *and* a picture on the clipboard → text is pasted, as today. *(Task 4)*

## File map

| File | Change |
|---|---|
| `crates/kanban-core/src/markdown.rs` | `Kind::Embed`, `Kind::YouTube`, `MediaKind`, `embed_file`, `youtube_id`, media lines are their own blocks |
| `crates/kanban-core/src/ops/files.rs` (new) | list, free name, remove and restore attachments |
| `crates/kanban-core/src/ops/mod.rs`, `describe.rs`, `store.rs`, `storage.rs` | the two ops, their wording, shared Recycle Bin restore |
| `crates/kanban/src/media.rs` (new) | import, clipboard, pictures, clip length, thumbnails, opening files |
| `crates/kanban/src/app/docs/audio.rs` (new) | the one playing clip |
| `crates/kanban/src/app/docs/media_view.rs` (new) | how media blocks look |
| `crates/kanban/src/app/docs/{mod,editor,toolbar,pages}.rs`, `app/mod.rs`, `app/watch.rs` | wiring |

---

### Task 1: Media blocks in Markdown

**Files:**
- Modify: `crates/kanban-core/src/markdown.rs`, `crates/kanban/src/app/docs/editor.rs` (only what's needed to compile: `editable`, `set_kind`, `block_view`)

**Interfaces:**
- Produces:
  - `Kind::Embed`: `Block::text` is what's between `![[` and `]]`.
  - `Kind::YouTube`: `Block::text` is the link.
  - `pub enum MediaKind { Image, Video, Audio }`
  - `pub fn media_kind(file: &str) -> Option<MediaKind>`, by extension, ignoring case. Image: png jpg jpeg gif webp bmp. Video: mp4 m4v mov webm mkv avi wmv. Audio: wav mp3 ogg flac.
  - `pub fn embed_file(text: &str) -> Option<&str>`: the file name of an embed's text, dropping a `|300` size.
  - `pub fn youtube_id(url: &str) -> Option<&str>`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn media_lines_are_blocks_and_round_trip() {
    let src = "Intro\n![[a.png]]\nmore\n\n![[clip.mp3]]\n\n![[b.jpg|300]]\n\nhttps://youtu.be/aqz-KE-bpKQ?t=5\n";
    let p = parse(src);
    let kinds: Vec<&Kind> = p.blocks.iter().map(|b| &b.kind).collect();
    assert_eq!(kinds, [&Kind::Text, &Kind::Embed, &Kind::Text, &Kind::Embed, &Kind::Embed, &Kind::YouTube]);
    assert_eq!(p.blocks[4].text, "b.jpg|300");
    assert_eq!(embed_file(&p.blocks[4].text), Some("b.jpg"));
    assert_eq!(serialize(&p), src);
    let mut q = p.clone();
    q.blocks.iter_mut().for_each(|b| b.source = None);
    assert_eq!(serialize(&q), src);
}

/// Review Focus 2.
#[test]
fn only_plain_media_names_are_embeds() {
    for s in ["![[..\\x.mp4]]", "![[../x.mp4]]", "![[C:\\x.mp4]]", "![[sub/x.png]]", "![[CON.png]]", "![[.thumbs.png]]", "![[x.png ]]", "![[run.exe]]", "![[Other note]]", "![[]]", "![[a.png]] text"] {
        let p = parse(&format!("{s}\n"));
        assert_eq!(p.blocks[0].kind, Kind::Markdown, "{s}");
        assert_eq!(serialize(&p), format!("{s}\n"));
    }
}

#[test]
fn youtube_ids() {
    for u in ["https://www.youtube.com/watch?v=aqz-KE-bpKQ", "https://youtube.com/watch?list=x&v=aqz-KE-bpKQ&t=3", "https://youtu.be/aqz-KE-bpKQ?si=1", "https://m.youtube.com/shorts/aqz-KE-bpKQ", "https://music.youtube.com/watch?v=aqz-KE-bpKQ", "http://www.youtube.com/live/aqz-KE-bpKQ", "https://www.youtube.com/embed/aqz-KE-bpKQ"] {
        assert_eq!(youtube_id(u), Some("aqz-KE-bpKQ"), "{u}");
    }
    for u in ["https://evil.com/youtube.com/watch?v=aqz-KE-bpKQ", "https://youtube.com.evil.com/watch?v=aqz-KE-bpKQ", "https://youtu.be/short", "https://youtu.be/aqz-KE-bpKQ9", "https://www.youtube.com/playlist?list=PL1", "youtu.be/aqz-KE-bpKQ", "https://youtu.be/aqz-KE-bpKQ \"x"] {
        assert_eq!(youtube_id(u), None, "{u}");
    }
    // A playlist is an ordinary line of text, not a read-only box.
    assert_eq!(parse("https://www.youtube.com/playlist?list=PL1\n").blocks[0].kind, Kind::Text);
}
```

Update the existing opaque-inputs test (`markdown.rs`, the list holding `"![[pic.png]]"` and `"https://youtu.be/abc"`): replace those two entries with `"![[a note]]"`. Add `![[pic.png]]` and the YouTube link to the byte-identical corpus test, also with `\r\n` line breaks.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p kanban-core markdown`
Expected: doesn't compile, `Kind::Embed` / `embed_file` / `youtube_id` not found.

- [ ] **Step 3: Implement in `markdown.rs`**

  - `embed_file`: take the part before the first `|`; accept it only when `media_kind` is `Some`, it doesn't start with `.`, has none of `[]#^`, and `crate::ops::docs::sanitize_title(name) == name` (that one check covers slashes, colons, reserved names and trailing dots).
  - `youtube_id`: only `http://` or `https://`; no whitespace, quotes or control characters anywhere; host exactly one of `youtube.com`, `www.youtube.com`, `m.youtube.com`, `music.youtube.com`, `youtu.be`; the ID is exactly 11 characters of `[A-Za-z0-9_-]` from `v=`, `/shorts/`, `/live/`, `/embed/`, or the first path part on `youtu.be`.
  - A `fn media_line(line: &str) -> bool` (line ending removed) is true for a modelled embed or a YouTube link. In `parse`, such a line outside a fence is a chunk by itself and also ends the chunk before it.
  - `model` returns the two kinds and no longer rejects other YouTube links.
  - `render`: `Embed` → `![[{text}]]`. `YouTube` → the text when `youtube_id` accepts it, otherwise `""` (a link still being typed isn't written).

- [ ] **Step 4: Make the app compile**

In `editor.rs`: `editable` is false for `Embed` and `YouTube`; `set_kind` clears spans for both; `block_view` shows both with the existing boxed "kept as written" look until Task 4. Delete `is_media` and its "coming soon" label.

- [ ] **Step 5: Run everything, then commit**

Run: `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`
Expected: all pass, no warnings.

```bash
git add -A crates && git commit -m "feat(core): pictures, video, audio and YouTube as page blocks"
```

---

### Task 2: Attachments on disk, removable and undoable

**Files:**
- Create: `crates/kanban-core/src/ops/files.rs`
- Modify: `crates/kanban-core/src/ops/mod.rs`, `describe.rs`, `store.rs:271-282`, `storage.rs`, `crates/kanban/src/app/watch.rs`

**Interfaces:**
- Consumes: `sanitize_title`, `media_kind` (Task 1)
- Produces:
  - `pub fn files_dir(docs_dir: &Path) -> PathBuf`: the `attachments` folder beside `docs`
  - `pub fn list_files(docs_dir: &Path) -> Vec<String>`: plain files, not starting with `.`, sorted ignoring case; a missing folder is empty
  - `pub fn create_free(dir: &Path, name: &str) -> std::io::Result<(String, std::fs::File)>`: creates and opens `name`, or `stem (2).ext`, `stem (3).ext`…
  - `Op::RemoveFile { name: String }`, inverse `Op::RestoreFile { name: String }`, and the other way round
  - `storage::restore_from_bin(path: &Path) -> Result<(), String>`, moved out of `Store` and used by both

- [ ] **Step 1: Write the failing tests**

```rust
// files.rs
#[test]
fn free_names_never_overwrite() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("attachments");
    let names: Vec<String> = (0..3).map(|_| create_free(&dir, "a.png").unwrap().0).collect();
    assert_eq!(names, ["a.png", "a (2).png", "a (3).png"]);
    // Characters that would break `![[…]]` or Windows are replaced.
    assert_eq!(create_free(&dir, "x[1]#^|?.mp3").unwrap().0, "x-1-----.mp3");
    assert!(create_free(&dir, &format!("{}.png", "n".repeat(300))).unwrap().0.ends_with("n.png"));
}

#[test]
fn removed_file_comes_back_on_undo() {
    let mut c = ctx_with_docs();
    let dir = files_dir(&c.docs_dir);
    std::fs::create_dir_all(dir.join(".thumbs")).unwrap();
    std::fs::write(dir.join("a.png"), b"pic").unwrap();
    assert_eq!(list_files(&c.docs_dir), ["a.png"]);
    let inv = apply(&mut c, &Op::RemoveFile { name: "a.png".into() }, Author::User, now()).unwrap().unwrap();
    assert!(list_files(&c.docs_dir).is_empty());
    apply(&mut c, &inv, Author::User, now()).unwrap();
    assert_eq!(std::fs::read(dir.join("a.png")).unwrap(), b"pic");
}

#[test]
fn remove_file_stays_inside_attachments() {
    let mut c = ctx_with_docs();
    for name in ["..\\board.json", "../docs/x.md", "C:\\x", ".thumbs", "", "nope.png"] {
        assert!(apply(&mut c, &Op::RemoveFile { name: name.into() }, Author::User, now()).is_err(), "{name}");
    }
}
```

In `describe.rs`: `RemoveFile` reads `Removed file a.png`, `RestoreFile` reads `Restored file a.png`. In `watch.rs`: `boards/b1/attachments/a.png` → `Some(Board("b1"))`, and `boards/b1/attachments/.thumbs/x.jpg` → `None`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test --workspace`
Expected: doesn't compile, `files` module and the ops are missing.

- [ ] **Step 3: Implement**

`create_free` cleans the stem (`sanitize_title`, then `[ ] # ^` → `-`, at most 100 characters), creates the folder, and loops on `File::create_new` until a name is free, so two files dropped together can't overwrite each other. `RemoveFile` accepts only a name that `sanitize_title` leaves unchanged, that doesn't start with `.`, and that is a file in the folder; it uses `trash::delete`. `restore_from_bin`'s message is `“{file name}” is no longer in the Recycle Bin`; keep the board message's meaning and update its test if the wording is asserted.

- [ ] **Step 4: Run everything, then commit**

Run: `cargo test --workspace` and clippy as in Global Constraints. Expected: pass, clean.

```bash
git add -A crates && git commit -m "feat(core): list, remove and restore a board's files"
```

---

### Task 3: Importing and loading media

**Files:**
- Create: `crates/kanban/src/media.rs`
- Modify: `crates/kanban/Cargo.toml` (the two dependency lines), `crates/kanban/src/main.rs` (`mod media;`)

**Interfaces:**
- Consumes: `media_kind`, `youtube_id`, `create_free`, `files_dir`
- Produces (all blocking; callers run them off the UI thread):

```rust
pub const MAX_BYTES: u64 = 200 * 1024 * 1024;
#[derive(Debug, Clone)]
pub enum Loaded {
    Picture { handle: iced::widget::image::Handle, width: u32, height: u32 },
    Clip(Option<Duration>),
    Broken(String),
}
/// Checks `src` and copies it into `dir`; returns its new name.
pub fn import(src: &Path, dir: &Path) -> Result<String, String>;
/// The clipboard's picture, saved as `Pasted image yyyymmddhhmmss.png`.
pub fn import_clipboard(dir: &Path) -> Result<String, String>;
fn save_dib(dib: &[u8], dir: &Path, now: jiff::civil::DateTime) -> Result<String, String>;
pub fn load(path: &Path) -> Loaded;
/// The cached thumbnail for a video ID, fetched on first use.
pub fn thumbnail(dir: &Path, id: &str) -> Loaded;
pub fn decoder(path: &Path) -> Result<rodio::Decoder<std::io::BufReader<std::fs::File>>, String>;
/// Opens a file or link in its default program.
pub fn open(target: &std::ffi::OsStr) -> Result<(), String>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paste { Picture, Files }
pub fn paste_kind(text: bool, picture: bool, files: bool) -> Option<Paste>;
/// `paste_kind` for what's on the clipboard now.
pub fn clipboard_kind() -> Option<Paste>;
pub fn clipboard_files() -> Vec<PathBuf>;
```

- [ ] **Step 1: Write the failing tests**

Test helper `pub fn wav(seconds: u32) -> Vec<u8>`: a 44-byte header plus silence, 8 kHz, mono, 16-bit. Make it `#[cfg(test)] pub(crate)`, because Tasks 4 and 5 use it.

| Test | Asserts |
|---|---|
| `imports_are_copied_under_free_names` | a 3×2 PNG and a 1 s WAV import; the second import of the same PNG is `pic (2).png`; the source files still exist |
| `bad_files_are_refused_and_leave_nothing` | text renamed `.png`, text renamed `.mp3`, an empty `.png` and a missing path all return `Err`, and the folder has no files |
| `too_large_is_refused` | a sparse 201 MB file (`File::set_len`) named `.mp4` gives `That file is 201 MB; files can be up to 200 MB` |
| `pictures_load_scaled_and_turned` | 3×2 PNG loads as 3×2 (never enlarged); 4000×10 loads 1720 wide; a JPG with EXIF orientation 6 swaps width and height |
| `clips_load_with_their_length` | `load` on `wav(2)` gives `Clip(Some(2 s))`; on a broken `.mp3` gives `Broken`; on a missing file gives `Broken` |
| `clipboard_picture_becomes_a_png` | `save_dib` on a hand-made 2×1 32-bit BITFIELDS DIB, at 2026-12-12 20:15:01, makes `Pasted image 20261212201501.png` with the right two pixels; on garbage returns `Err` |
| `text_wins_over_a_picture` | Review Focus 5: `paste_kind(true, true, false) == None`, `(false, true, false) == Some(Picture)`, `(false, false, true) == Some(Files)`, `(false, true, true) == Some(Files)`, `(false, false, false) == None` |
| `cached_thumbnail_needs_no_network` | with a valid JPG at `.thumbs/aqz-KE-bpKQ.jpg`, `thumbnail` returns a `Picture` |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p kanban media`
Expected: doesn't compile.

- [ ] **Step 3: Implement `media.rs`**

  - Pictures: `ImageReader::open(..).with_guessed_format()`, keep the crate's default memory limits, apply `decoder.orientation()`, and shrink only when wider than 1720 or taller than 4096. Build the handle with `Handle::from_rgba`.
  - `import` checks first, copies second: size, then a full decode for pictures and `decoder()` for audio. Video gets only the size check (nothing here can decode it). On a failed copy, remove the new file.
  - `thumbnail`: if the cached file is missing, run `%SystemRoot%\System32\curl.exe` by full path, with `CREATE_NO_WINDOW`, and `--silent --fail --location --proto =https --proto-redir =https --max-time 10 --max-filesize 2000000 -o <id>.jpg.tmp https://i.ytimg.com/vi/<id>/mqdefault.jpg`; decode it, then rename. Any failure removes the `.tmp` and returns `Broken`.
  - `open`: `ShellExecuteW(0, "open", target, null, null, SW_SHOWNORMAL)`; a result of 32 or less is an error. Only Task 4 and Task 6 call it, and only with a modelled media file or an accepted YouTube link.
  - `clipboard_kind` uses `clipboard_win::is_format_avail` with 13 (text), 8 (DIB) and 15 (files).

- [ ] **Step 4: Run everything, then commit**

Run: the workspace tests and clippy. Expected: pass, clean.

```bash
git add -A Cargo.lock crates && git commit -m "feat(app): import and load pictures, clips and thumbnails"
```

---

### Task 4: Media in pages

**Files:**
- Create: `crates/kanban/src/app/docs/media_view.rs`
- Modify: `crates/kanban/src/app/docs/{mod,editor,toolbar,pages}.rs`, `crates/kanban/src/app/mod.rs` (`update`)

**Interfaces:**
- Consumes: Tasks 1–3
- Produces:
  - `docs::State { files: Vec<String>, media: HashMap<PathBuf, Option<Loaded>>, … }` (`None` = loading)
  - `docs::Msg`: `PickFile(bool)` (true = media), `PasteMedia(Paste)`, `Imported { title: String, dir: PathBuf, result: Result<String, String> }`, `Loaded(PathBuf, Loaded)`, `OpenFile(String)`, `OpenLink(String)`
  - `editor::Msg`: `Remove(usize)`, `YouTube(usize, String)`
  - `Editor::insert_media(&mut self, kind: Kind, text: String) -> Option<usize>`
  - `App::load_media(&mut self) -> Task<Message>`
  - `media_view::view<'a>(app: &'a App, i: usize, b: &'a Block) -> Element<'a, Message>`; `editor::view` now takes `&App` as well

- [ ] **Step 1: Write the failing editor tests** (`editor.rs`)

```rust
#[test]
fn media_replaces_an_empty_line_and_typing_goes_on_below() {
    let mut e = Editor::load("P", "one\n\ntwo\n");
    e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
    assert_eq!(e.insert_media(Kind::Embed, "a.png".into()), Some(2));
    // A second file dropped right after goes below the first.
    assert_eq!(e.insert_media(Kind::Embed, "b.png".into()), Some(3));
    assert_eq!(kinds(&e), [Kind::Text, Kind::Embed, Kind::Embed, Kind::Text, Kind::Text]);
    let md = markdown::serialize(&e.page);
    assert!(md.starts_with("one\n\n![[a.png]]\n\n![[b.png]]\n") && md.ends_with("two\n"), "{md:?}");
}

#[test]
fn media_can_be_removed_and_leaves_a_line_to_type_on() {
    let mut e = Editor::load("P", "![[a.png]]\n\nafter\n");
    assert_eq!(e.update(Msg::Remove(0)), Some(0));
    assert_eq!(markdown::serialize(&e.page), "after\n");
    let mut e = Editor::load("P", "![[a.png]]\n");
    e.update(Msg::Remove(0));
    assert!(e.page.blocks.iter().any(|b| editable(&b.kind)));
}

#[test]
fn youtube_link_becomes_a_card() {
    let link = "https://youtu.be/aqz-KE-bpKQ";
    let mut e = Editor::load("P", "");
    e.update(Msg::Edit(0, Action::Edit(Edit::Paste(link.to_string().into()))));
    assert_eq!((e.page.blocks[0].kind.clone(), e.page.blocks[0].text.as_str()), (Kind::YouTube, link));
    let mut e = Editor::load("P", "");
    typed(&mut e, 0, link);
    assert_eq!(e.update(Msg::Enter(0)), Some(1));
    assert_eq!(kinds(&e), [Kind::YouTube, Kind::Text]);
    // Inside a sentence it stays text.
    let mut e = Editor::load("P", "see \n");
    e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
    e.update(Msg::Edit(0, Action::Edit(Edit::Paste(link.to_string().into()))));
    assert_eq!(kinds(&e), [Kind::Text]);
    // From the menu: typed into the card until it's a real link.
    let mut e = Editor::load("P", "");
    e.update(Msg::SetKind(0, Kind::YouTube));
    e.update(Msg::YouTube(0, "nope".into()));
    assert!(!markdown::serialize(&e.page).contains("nope"));
    e.update(Msg::YouTube(0, link.into()));
    assert!(markdown::serialize(&e.page).contains(link));
}
```

- [ ] **Step 2: Write the failing app tests** (`docs/mod.rs`)

| Test | Asserts |
|---|---|
| `dropped_media_lands_in_the_page_and_files` | `Dropped` on a media file returns a task (`units() > 0`) and changes nothing yet; after `Imported { title: "A", dir, result: Ok("pic.png") }` the page contains `![[pic.png]]` |
| `code_files_still_become_snippets` | dropping `x.ps1` still inserts a code block with no import |
| `late_import_never_lands_on_another_page` | Review Focus 4: `Imported` for page `A` while `B` is open leaves `B` unchanged and toasts `“A” isn't open any more; the file is in Files`; the same with another board's `dir` and an equal page title |
| `failed_import_says_why` | `Imported` with `Err("…")` toasts that text and the page is unchanged |
| `missing_file_loads_once_it_appears` | Review Focus 1: a page with `![[a.png]]` and no file queues no load; after the file is written and `refresh_docs` runs, `load_media` returns a task and `media` holds `None` for its path; after the file is deleted and refreshed, the entry is gone |
| `each_file_is_loaded_once` | a second `load_media` returns a task with 0 units |
| `open_file_only_opens_known_media` | `OpenFile` with a name not in `files`, or with no media extension (`run.exe`), toasts an error and opens nothing |

Run: `cargo test -p kanban docs`. Expected: doesn't compile.

- [ ] **Step 3: Implement the editor part**

  - `insert_media` replaces the focused block when it's an empty Text block, otherwise goes after it (`insert_after_focus`). It then focuses the next block if that's an empty Text block, or adds one there, and returns that index.
  - `Remove`: hand the removed block's `gap` to the one above, as `Backspace` does; make sure one editable block is left; focus the nearest one.
  - Pasting a YouTube link into an empty Text block, and Enter on a Text block that is only a YouTube link, both go through `set_kind(i, Kind::YouTube)`.
  - In `bind`, Ctrl+V outside code asks `media::clipboard_kind()`; when `Some(k)`, it returns `Custom(docs::Msg::PasteMedia(k))`.

- [ ] **Step 4: Implement the app part**

  - `refresh_docs` also refills `files`, and drops `media` entries whose file is gone. `open_doc` clears `media`.
  - `App::update` batches `self.load_media()` after every message. It returns `Task::none()` unless the Docs tab shows a page, and starts a load (`Task::perform` around `tokio::task::spawn_blocking`) for each Image and Audio embed in `files`, and each YouTube thumbnail, that has no entry yet.
  - `Loaded(path, _)` is stored only if that path is still marked loading.
  - `add_file` returns a `Task`: media extensions are imported in the background, anything else stays a code file as now. `PasteMedia(Files)` runs `add_file` for each copied file. `PasteMedia(Picture)` imports the clipboard.
  - Toolbar: + Insert gains `Image, video or audio…` (`PickFile(true)`, with a filter listing the media extensions) and `YouTube link` (a normal `Choice`). Leave YouTube out of the Style list.

- [ ] **Step 5: Implement `media_view.rs`**

| Block | Look |
|---|---|
| Image | the picture at its own size, at most the page width, with a small muted caption row: file name, then × |
| Video | a boxed card: `film` icon, file name, `Opens in your video player`, then Open and ×; clicking the card opens it |
| YouTube | a boxed card: 160 px wide thumbnail (or a `circle-play` icon when there is none), `YouTube`, the link, then Open and ×; clicking the card opens the browser |
| YouTube, no link yet | a text field `Paste a YouTube link`, with ID `block_id(i)`; when not empty and not accepted, a hint `That isn't a link to a YouTube video` |
| Audio | file name and length in a box with × (the player comes in Task 5) |
| Loading / missing / broken | the same box with `Loading…`, `“a.png” isn't in this board's files`, or `Couldn't read “a.png”: …`, and × |

  × is `icons::ui("x", …)` sending `Remove(i)`. Use the existing `boxed`, `button_ghost` and `tok()` styles. All icon names in this plan exist in the bundled Lucide set.

- [ ] **Step 6: Run everything, then commit**

Run: the workspace tests and clippy. Expected: pass, clean.

```bash
git add -A crates && git commit -m "feat(app): pictures, video and YouTube cards in pages"
```

---

### Task 5: The audio player

**Files:**
- Create: `crates/kanban/src/app/docs/audio.rs`
- Modify: `crates/kanban/src/app/docs/{mod,media_view}.rs`, `crates/kanban/src/app/mod.rs` (`update`, `subscription`)

**Interfaces:**
- Consumes: `media::decoder`, `Loaded::Clip`
- Produces:

```rust
/// The one clip that's playing or paused.
pub struct Playing { pub path: PathBuf, player: rodio::Player, _out: rodio::MixerDeviceSink, start: Duration }
impl Playing {
    pub fn start(path: &Path, at: Duration, paused: bool) -> Result<Playing, String>;
    pub fn position(&self) -> Duration; // start + player.get_pos()
    pub fn paused(&self) -> bool;
    pub fn toggle(&self);
    pub fn ended(&self) -> bool;
}
/// `at`, kept clear of the clip's end (see "What the spike showed").
pub fn seek_target(at: f32, total: Option<Duration>) -> Duration;
/// `1:05`, or `1:02:05` from an hour up.
pub fn clock(d: Duration) -> String;
```

  - `docs::State { audio: Option<Playing>, scrub: Option<(PathBuf, f32)>, … }`
  - `docs::Msg`: `Play(PathBuf)`, `Scrub(PathBuf, f32)`, `ScrubDone`, `AudioTick`

- [ ] **Step 1: Write the failing tests**

```rust
/// Review Focus 3.
#[test]
fn seeking_stays_clear_of_the_end() {
    let total = Some(Duration::from_secs(10));
    assert_eq!(seek_target(10.0, total), Duration::from_millis(9900));
    assert_eq!(seek_target(99.0, total), Duration::from_millis(9900));
    assert_eq!(seek_target(-1.0, total), Duration::ZERO);
    assert_eq!(seek_target(f32::NAN, total), Duration::ZERO);
    assert_eq!(seek_target(5.0, Some(Duration::from_millis(50))), Duration::ZERO);
}

#[test]
fn clock_reads_like_a_player() {
    let at = |s| clock(Duration::from_secs(s));
    assert_eq!([at(0), at(65), at(3725)], ["0:00", "1:05", "1:02:05"]);
}

#[test]
fn unplayable_clip_is_an_error_not_a_crash() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("x.mp3");
    std::fs::write(&p, b"nope").unwrap();
    assert!(Playing::start(&p, Duration::ZERO, false).is_err());
}
```

Also in `docs/mod.rs`: `clip_stops_when_its_page_is_left` covers a pure helper `fn keeps_playing(&self, path: &Path) -> bool`. It's true only on the Docs tab, with a page open that embeds the file, and the file still in `files`. Assert false after each of: another tab, another page, `Remove` on the block, and removing the file.

Add one `#[ignore]` test, `plays_seeks_and_ends`, that uses a real sound device with `wav(2)`: start at 1.9 s, and within 1 s `ended()` is true; start at 1 s paused, and `position()` is 1 s.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p kanban audio`. Expected: doesn't compile.

- [ ] **Step 3: Implement**

  - `start`: open the decoder, `try_seek` on the decoder when `at > 0` (an error there is returned), then `DeviceSinkBuilder::open_default_sink()`, `log_on_drop(false)`, a new `Player`, pause it first if asked, then append. Never call `Player::try_seek`; leave a one-line comment saying why.
  - `Play(path)`: toggles when it's the current clip, otherwise replaces it (one clip at a time). A failure toasts `Couldn't play “x.mp3”: …`.
  - `Scrub` only moves the slider. `ScrubDone` restarts the clip at `seek_target`, keeping it paused if it was paused; on a clip that isn't playing it starts there.
  - `App::update` drops `audio` when `ended()` or not `keeps_playing`. `subscription` adds `iced::time::every(250 ms)` → `AudioTick` only while a clip is playing and not paused.
  - The block: a round play/pause button (`play` / `pause` icons), the file name, an iced `slider` over `0.0..=total` with `on_release`, `elapsed / total`, and ×. Without a known length, show elapsed time and no slider.

- [ ] **Step 4: Run everything, then commit**

Run: the workspace tests, clippy, then `cargo test -p kanban plays_seeks_and_ends -- --ignored`. Expected: all pass, clean.

```bash
git add -A crates && git commit -m "feat(app): play audio clips in pages"
```

---

### Task 6: The Files list, and a hands-on check

**Files:**
- Modify: `crates/kanban/src/app/docs/{mod,pages}.rs`

**Interfaces:**
- Consumes: `State::files`, `Op::RemoveFile`, `Msg::OpenFile`
- Produces: `docs::Msg::RemoveFile(String)`

- [ ] **Step 1: Write the failing test** (`docs/mod.rs`)

`removed_file_is_undoable_from_its_toast`: write `a.png` into the folder, open a page that embeds it, send `RemoveFile("a.png")`. Assert that `files` is empty, the page's Markdown is unchanged, and the last toast has an undo target. Undo it through `UndoToast` and assert that `files == ["a.png"]` again.

Run: `cargo test -p kanban removed_file`. Expected: doesn't compile.

- [ ] **Step 2: Implement**

`RemoveFile` stops that clip if it's playing (Windows can't move a file that's in use), then runs `Op::RemoveFile` through `run_op`. In `pages.rs`, under the page list, when `files` isn't empty: a muted `Files` heading, then one row per file with an icon by kind (`image`, `film`, `music`, otherwise `file`), the name on one line (cut off, not wrapped), and a `trash-2` button. Clicking a media file's name opens it; other files' names aren't clickable.

- [ ] **Step 3: Run everything, then commit**

Run: the workspace tests and clippy. Expected: pass, clean.

```bash
git add -A crates && git commit -m "feat(app): the board's Files list"
```

- [ ] **Step 4: Check it by hand in a test copy with scratch data**

Never use the owner's data folder or stop their running app. Ask before taking the screen or using their clipboard. Check:

  - a picture, video, MP3, OGG, FLAC and WAV added from + Insert, and one dropped from Explorer
  - a pasted screenshot; pasted Excel cells still paste as text
  - play, pause, jump, play to the end, then play again; start a second clip while one plays
  - a YouTube link with and without a connection; Open goes to the browser
  - removing a file while it's playing, then Undo
  - a page with a missing file; Small and Large text sizes
  - page text on disk is unchanged apart from what was added

## Left out on purpose

- The `|300` picture size from Obsidian is kept in the file but not applied.
- Animated GIFs show their first picture only.
- SVG files are still added as code.
- Files removed from a page stay in the Files list until removed there; nothing is cleaned up automatically.
- A file changed outside the app under the same name shows its old picture until the page is reopened.
- An MP3 without a length header can show the wrong total time.
- Claude gets no new tools. It can already write `![[file]]` and YouTube links through `write_doc`.
