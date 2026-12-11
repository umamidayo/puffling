# Stage 6a: Docs Tab and Block Editor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Each board gets a Docs tab: a page list and a block editor that looks like a normal document (no visible Markdown), shows bold, italic, inline code and links as you type, and saves Obsidian-style Markdown without changing anything the user didn't touch.

**Architecture:** A new `kanban_core::markdown` module splits a page into blocks. Each block keeps its exact source text, and is modelled only if writing it back reproduces that text byte for byte; otherwise it's an opaque Markdown block. Saving writes untouched blocks' source verbatim. In the app, every text block is an iced `text_editor` with a highlighter fed from the block's style spans (spike 2026-12-11: bold, italic, inline code, link colour and a live Ctrl+B all worked). Saves go through the existing undoable `Op::WriteDoc` / `Op::RenameDoc`.

**Tech Stack:** Rust, iced =0.14.0 (`text_editor`, `advanced::text::highlighter`), kanban-core. No new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-11-kanban-design.md` (§3 anti-goals, §6.2 `docs/<Page Title>.md`, §6.4 doc conflicts, §6.5 undo, §7.4 Docs, §9 tests, §10 build order, §11 risks).

**Stage 6 split (ruling):** stage 6 is three plans. **6a** (this one) covers the Docs tab, the block editor, inline formatting and the lossless round-trip. **6b** covers code-snippet colouring, collapsing, paste-to-snippet and snippets in comments (§7.5). **6c** covers attachments, image, local video, YouTube and audio blocks, and the Files list. In 6a, embeds (`![[x]]`) and bare YouTube lines are opaque blocks shown as a "media" card.

## Global Constraints

- Blocks in 6a: Text, Heading (`# `), Subheading (`## `), Bullet item (`- `), Callout (Warning, Tip, Note, Danger, as `> [!warning] Title`), Code snippet (fenced, with a language), Code file (fenced, with `title="name"`), Divider (`---`), and Markdown (opaque, read-only).
- Inline styles: **bold** (`**x**`), *italic* (`*x*`), `inline code` (`` `x` ``) and links (`[text](url)`). Ctrl+B / Ctrl+I / Ctrl+E toggle them, Ctrl+K adds a link, and typing `**word**` or `*word*` converts it.
- Ways to add blocks: a toolbar (style dropdown, B, I, `</>`, + Insert), a `/` menu on an empty line, Enter for a new block (continues a list), Backspace on an empty block (converts it to Text, then removes it), and Markdown shortcuts at the start of a line (`# `, `## `, `- `, `> `, ```` ``` ````).
- **Lossless:** opening a page and saving it after editing one block leaves every other byte identical (line endings, trailing spaces, blank lines, missing final newline, front matter, tables, HTML, footnotes, deep lists).
- Pages autosave about 500 ms after typing stops.
- Doc conflicts: if the page changes on disk while there's unsaved typing, the typing is never dropped. A bar says "Claude changed this page. **Show Claude's version** / **Keep mine**".
- Files are `docs/<sanitize_title(title)>.md`. A rename renames the file, and a clash gets " (2)".
- The page text uses the active theme tokens and `theme::ts()` sizes: Text 14, Subheading 17, Heading 21.

## Review Focus

1. **A hand-written page with things the editor doesn't model**, opened and saved after editing one paragraph. Every other byte must be unchanged: CRLF endings, trailing spaces, tabs, no final newline, YAML front matter, tables, HTML, footnotes, nested lists. → Task 1 tests `untouched_page_is_byte_identical`, `editing_one_block_keeps_the_rest`.
2. **Claude (or another program) writes the page while the user has unsaved typing.** The typing must not be lost, and the conflict bar appears. → Task 6 test `disk_change_with_unsaved_typing_shows_conflict_bar`.
3. **Typing then switching page, tab or board, or closing the window, within the 500 ms debounce.** The pending text must be saved. → Task 6 test `pending_save_flushes_on_page_switch_and_close`.
4. **Inline spans next to multi-byte characters** (é, emoji), and edits across a span's edge (delete through it, paste over it). No panic on a non-char-boundary offset, and spans stay on the right text. → Task 4 tests `spans_follow_edits_with_multibyte_text`, `deleting_across_a_span_trims_it`.
5. **Page titles with characters Windows forbids, or the same title twice.** These must create a safe, distinct file. → Task 2 test `new_and_renamed_pages_get_safe_unique_files`.

---

### Task 1: Markdown blocks with a lossless round-trip (core)

**Files:**
- Create: `crates/kanban-core/src/markdown.rs` (register it in `lib.rs`)

**Interfaces:**
- Produces:
  - `pub struct Page { pub blocks: Vec<Block>, pub crlf: bool }`
  - `pub struct Block { pub kind: Kind, pub text: String, pub spans: Vec<Span>, pub source: Option<String> }`.
    - `text` is the visible text, with no Markdown markers.
    - `source` is the exact original bytes of the block, including the blank lines after it. `None` means new or edited, so it's serialized fresh.
  - `pub enum Kind { Text, Heading, Subheading, Bullet, Callout { kind: CalloutKind, title: String }, Code { lang: String, file: Option<String> }, Divider, Markdown }`. For `Markdown`, `text` holds the raw source.
  - `pub enum CalloutKind { Warning, Tip, Note, Danger }`.
  - `pub struct Span { pub range: Range<usize>, pub style: Style }` holds byte offsets into `text`, always on char boundaries.
  - `pub enum Style { Bold, Italic, Code, Link(String) }`.
  - `pub fn parse(src: &str) -> Page`, `pub fn serialize(page: &Page) -> String`, `pub fn inline_parse(md: &str) -> Option<(String, Vec<Span>)>`, `pub fn inline_render(text: &str, spans: &[Span]) -> String`.

Rules:
- Split the source into chunks. A fenced code block (```` ``` ```` up to the closing fence) is one chunk. Otherwise chunks are runs of non-blank lines, and each `- ` line is its own chunk. Each chunk's `source` includes the blank lines that follow it.
- Classify each chunk. If the chunk doesn't fit a kind, or `render(kind, text, spans)` plus the trailing blank lines doesn't equal its `source` exactly, it becomes `Markdown`. That per-block self-check is the lossless guard.
- `serialize` writes `source` for blocks that have one. A block without one is rendered fresh, followed by one blank line (`\n\n`, or `\r\n\r\n` when `crlf`), except that consecutive Bullets get a single newline. If the page's last block had no final newline and is untouched, none is added.
- `inline_parse` returns `None` for anything it doesn't model (`__x__`, `~~x~~`, raw HTML, reference links, escapes), so that block becomes `Markdown`.

- [ ] **Step 1: Failing tests:**
  - `untouched_page_is_byte_identical`: a corpus string with CRLF, front matter, a table, HTML, a footnote, a 3-level list, trailing spaces, a tab, no final newline, a callout, a code file and inline styles gives `serialize(&parse(s)) == s`.
  - `editing_one_block_keeps_the_rest`: parse the corpus, change one Text block's `text` and set its `source = None`; the output differs from the input only inside that block's span of bytes.
  - `kinds_parse` (one assertion per kind, including the `title="x"` code file and the 4 callout kinds).
  - `inline_round_trip` (`"a **b** *c* `d` [e](http://x)"` gives text `"a b c d e"`, 4 spans, and renders back identically).
  - `unknown_inline_becomes_markdown_block` (`"~~gone~~"`).
- [ ] **Step 2: Run** `cargo test -p kanban-core markdown`. Expected: FAIL (module missing).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p kanban-core`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): markdown blocks with lossless round-trip`

### Task 2: Docs tab and page list

**Files:**
- Create: `crates/kanban/src/app/docs/mod.rs` (state, messages), `crates/kanban/src/app/docs/pages.rs` (page list view)
- Modify: `crates/kanban/src/app/mod.rs` (`BoardTab::Docs`, `Message::Docs(docs::Msg)`), `crates/kanban/src/app/board_view.rs` (third tab "Docs (n)")

**Interfaces:**
- Consumes: `ops::docs::{list_docs, read_doc, doc_path, sanitize_title}`, `Op::WriteDoc { title, text }`, `Op::RenameDoc { from, to }`.
- Produces:
  - `docs::State { pages: Vec<String>, open: Option<Editor>, rename: Option<(String, String)>, delete_ask: Option<String> }`, held in `App.docs`.
  - `docs::Msg { Open(String), New, StartRename(String), RenameInput(String), CommitRename, AskDelete(String), Delete, CancelDelete, Editor(editor::Msg) }`.
  - `App::docs_dir() -> PathBuf`.

Rules:
- The left column lists pages, with "+ New page" (which creates "Untitled" via `WriteDoc` with empty text and opens it). The right side is the editor, or "Pick or create a page".
- Rename is inline (a double-click or the context ✎) and runs `RenameDoc`. Delete asks first, then runs `WriteDoc { text: None }`, which is undoable.
- A new page or rename to an existing title uses the next free " (2)", " (3)" name.

- [ ] **Step 1: Failing tests:** `docs_tab_lists_pages`; `new_and_renamed_pages_get_safe_unique_files` (New twice gives "Untitled" and "Untitled (2)"; renaming to `a/b:c` gives the file `a-b-c.md`); `delete_asks_then_is_undoable`.
- [ ] **Step 2: Run** `cargo test -p kanban docs`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): docs tab and page list`

### Task 3: Block editor rendering

**Files:**
- Create: `crates/kanban/src/app/docs/editor.rs`, `crates/kanban/src/app/docs/spans.rs` (the highlighter)

**Interfaces:**
- Consumes: Task 1 `Page`, `Block`, `Kind`, `Span`.
- Produces:
  - `editor::Editor { title: String, page: Page, contents: Vec<text_editor::Content>, focus: Option<usize>, dirty_at: Option<Instant>, conflict: Option<String> }`. There's one `Content` per block, created from `block.text`.
  - `editor::Msg { Edit(usize, text_editor::Action), Focus(usize), ... }`.
  - `spans::SpanHl`, an iced `Highlighter` whose `Settings = Vec<(usize /*line*/, Range<usize> /*bytes in line*/, Style)>`, with `spans::line_spans(text, &[Span]) -> Settings`. Spans that cross lines are split per line.

Rules:
- Text, Heading, Subheading, Bullet (a dot to the left) and Callout (a tinted box with an icon and an editable title line) are `text_editor`s with `SpanHl`, borderless, with sizes from the Global Constraints.
- Code shows a header with the language or file name, and a monospace `text_editor` (no colouring until 6b). Divider is a line.
- Markdown blocks show their raw text in a muted monospace read-only box labelled "Markdown (kept as written)". Embed and YouTube lines are a muted card labelled "Media (coming soon)" showing the raw line.
- The page title is an input at the top.

- [ ] **Step 1: Failing tests:** `line_spans_split_across_lines` (a bold span over `"ab\ncd"` gives two line ranges); `editor_builds_one_content_per_block`.
- [ ] **Step 2: Run** `cargo test -p kanban spans editor_builds`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): block editor rendering`

### Task 4: Editing text and keeping styles attached

**Files:**
- Modify: `crates/kanban/src/app/docs/editor.rs`, `crates/kanban/src/app/docs/spans.rs`

**Interfaces:**
- Produces:
  - `spans::adjust(spans: &mut Vec<Span>, old: &str, new: &str)`. It finds the changed range by common prefix and suffix, rounded to char boundaries. Spans after the change shift, spans inside it shrink, and empty spans are dropped. Typing at a span's end extends it, except for Link and Code.
  - `spans::toggle(spans: &mut Vec<Span>, range: Range<usize>, style: Style)`: on if any part of the range lacks the style, off otherwise. It merges adjacent same-style spans.
  - `spans::convert_markers(text: &mut String, spans: &mut Vec<Span>) -> bool`, for typed `**word**` and `*word*`.

Rules:
- Every `Edit` runs the action on that block's `Content`, then `adjust`, then `convert_markers`, then marks the block edited (`source = None`) and sets `dirty_at`.
- Ctrl+B / Ctrl+I / Ctrl+E use `text_editor::key_binding` with `Binding::Custom`, the same way the spike did, and work on the selection, converted from (line, column) to byte offsets. Ctrl+K opens a small link input for the selection.

- [ ] **Step 1: Failing tests:** `spans_follow_edits_with_multibyte_text` (`"é **b** 😀"`, insert before, inside and after the span); `deleting_across_a_span_trims_it`; `toggle_bold_on_and_off`; `typed_markers_convert`; `selection_to_byte_range_handles_multiline`.
- [ ] **Step 2: Run** `cargo test -p kanban spans`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): inline formatting that follows edits`

### Task 5: Block commands (Enter, Backspace, arrows, shortcuts, toolbar, / menu)

**Files:**
- Modify: `crates/kanban/src/app/docs/editor.rs`
- Create: `crates/kanban/src/app/docs/toolbar.rs`

**Interfaces:**
- Produces: `editor::Msg { Split(usize), JoinBack(usize), Cross(usize, Dir), SetKind(usize, Kind), Insert(usize, Kind), Slash(Option<usize>) }` (plus the Task 3 ones) and `editor::shortcut(text: &str) -> Option<(Kind, usize /*prefix bytes*/)>`.

Rules (all through `key_binding` on the focused block):
- Enter at the caret splits the block, and the new block is a Bullet if this one is, otherwise Text. Enter on an empty Bullet turns it into Text. Shift+Enter is a newline inside the block. Code blocks keep Enter as a newline.
- Backspace at column 0: an empty non-Text block becomes Text, an empty Text block is removed (focus goes to the previous block's end), and a non-empty block merges into the previous text-like block, keeping spans shifted.
- Up on the first line and Down on the last line move focus to the neighbouring block.
- Typing a shortcut prefix at the start of a Text block changes its kind and removes the prefix. `> ` makes a Note callout, and ```` ``` ```` makes a Code block.
- `/` in an empty block opens a menu of block kinds; Esc closes it.
- The toolbar has a style dropdown for the focused block, B, I and `</>` (toggle on the selection), and "+ Insert", which inserts a block after the focused one.
- Changing a block's kind clears its `source`, so it's serialized fresh.

- [ ] **Step 1: Failing tests:** `enter_splits_and_continues_list`; `backspace_on_empty_converts_then_removes`; `backspace_at_start_merges_with_spans`; `markdown_shortcuts_change_kind`; `insert_and_slash_add_block`.
- [ ] **Step 2: Run** `cargo test -p kanban editor`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): block commands, toolbar and slash menu`

### Task 6: Autosave, flush and the conflict bar

**Files:**
- Modify: `crates/kanban/src/app/docs/mod.rs`, `crates/kanban/src/app/docs/editor.rs`, `crates/kanban/src/app/mod.rs` (tick, disk events, tab/board/close flush), `crates/kanban/src/app/titlebar.rs` (flush before `iced::exit()`)

**Interfaces:**
- Consumes: Task 1 `serialize`; the existing disk watcher `DiskEvent::Board(id)`; `run_op(Op::WriteDoc)`; the existing `Message::Tick` (every 500 ms; make sure it also runs while a page is dirty).
- Produces: `App::flush_doc(&mut self)` saves now if dirty. `editor::Editor.saved_text: String` holds the text last written or read, used to spot outside changes.

Rules:
- The tick saves when `dirty_at` is older than 500 ms. The save runs `Op::WriteDoc { title, text: Some(serialize(&page)) }`, which is undoable, then sets `saved_text`.
- Opening another page, leaving the Docs tab, switching board, and the title-bar close all call `flush_doc` first.
- On a disk event for this board, re-read the open page. If it differs from `saved_text`:
  - with no unsaved edits, reload it quietly;
  - with unsaved edits, keep the user's blocks and set `conflict = Some(disk_text)`. The bar's "Show Claude's version" loads the disk text (the user's text stays reachable by Ctrl+Z / Activity once saved). "Keep mine" saves over it.
- Ctrl+Z in the Docs tab uses the app's existing undo, which steps back one save of the page and reloads it. Ruling: there's no per-keystroke undo inside a block (iced 0.14's `text_editor` has none). Cost: undo granularity is one autosave, about 500 ms of typing.

- [ ] **Step 1: Failing tests:** `autosave_after_debounce_writes_markdown`; `pending_save_flushes_on_page_switch_and_close` (page switch, tab switch, board switch, `titlebar::Msg::Close`); `disk_change_with_unsaved_typing_shows_conflict_bar`; `disk_change_without_edits_reloads_quietly`; `keep_mine_and_show_theirs`.
- [ ] **Step 2: Run** `cargo test -p kanban docs`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): doc autosave and conflict bar`

### Task 7: Linked doc on cards, then the manual check

**Files:**
- Modify: `crates/kanban/src/app/card_editor.rs` (a "Linked doc" pick_list of pages plus "None"), `crates/kanban/src/app/board_view.rs` (a `file-text` icon on the card face when `linked_doc` is set; clicking it opens the Docs tab at that page)

**Interfaces:**
- Consumes: `Card.linked_doc: Option<String>`, `CardPatch { linked_doc: Some(Option<String>), .. }` (check the field's patch shape in `ops/cards.rs`), Task 2 `docs::Msg::Open`.

- [ ] **Step 1: Failing tests:** `card_editor_sets_linked_doc`; `linked_doc_icon_opens_page`.
- [ ] **Step 2: Run** `cargo test -p kanban linked_doc`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace` and clippy. Expected: PASS, clean.
- [ ] **Step 5: Commit** `feat(app): link cards to doc pages`
- [ ] **Step 6: Manual check** on a scratch `KANBAN_DATA_DIR`, with a hand-written page containing a table, HTML and CRLF endings:
  - Edit one paragraph and compare the file bytes.
  - Bold, italic and code with the keys and the toolbar.
  - Typed `**x**`.
  - Enter and Backspace across blocks, including lists.
  - The `/` menu and each Markdown shortcut.
  - Rename and delete with undo.
  - A Claude `write_doc` (via the scratch fake client) during typing shows the conflict bar.
  - Close the window right after typing, then reopen, and the text is there.
