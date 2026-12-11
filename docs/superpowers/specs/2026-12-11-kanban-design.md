# Kanban — design

**Date:** 2026-12-11 · **Status:** draft for approval
**Behaviour reference:** `.superpowers/brainstorm/35805-1797010867/content/prototype-v5.html` (throwaway web mockup; open it in a browser to see every interaction described here. None of its code carries over.) **Where the prototype and this document disagree, this document wins.**

Items marked **(owner)** were decided by the product owner during design. Items marked **(call)** are design calls made while writing this, which the owner can still overturn. Unmarked items follow directly from one of those.

---

## 1. Intent

A native Windows desktop Kanban app, written in Rust, that a single person can use for coding projects or anything else, and that **Claude can drive over MCP** as a first-class collaborator: creating, moving and commenting on cards, and keeping docs up to date. **(owner)**

Why it exists:
- The owner wants their own board, not a web SaaS. No Electron, no webview, no browser tech. **(owner)**
- Project management should be automatable by Claude. Every change Claude makes must be visible and reversible.
- The app should be general-purpose, not tied to coding. Priorities, types and tags are user-defined, and a "home" board with errands and bills should feel as natural as a coding board. **(owner)**
- Docs (READMEs, guides, gotchas) live next to the board and must be friendly to non-engineers ("business managers"), while staying plain Markdown files underneath. **(owner)**

Who uses it: first the owner, solo. Sharing with others is a "maybe later". **(owner)**

## 2. Goals, non-goals, anti-goals

**Goals (version 1)**
1. A fast, good-looking, animated board where moving cards feels physical: lift, slide, settle. **(owner)**
2. Claude can do everything a user can do through MCP, with the user in control of how much. **(owner)**
3. Everything visual can be customized: colors, icons, layout, card size, themes. **(owner)**
4. Docs and code snippets are first-class: paste a PowerShell command or a whole script and it's kept, colored and copyable. **(owner)**
5. Data is plain files on disk that other tools can read (Obsidian-style). **(owner)**

**Non-goals for version 1** (call, unless noted)
- Multi-user sync, accounts, sharing. The storage design must not block adding them later. **(owner: "maybe later")**
- Fully custom card fields (Notion-style properties). Editable priorities, types and tags cover the need. **(owner agreed to this smaller option)**
- Turning features off or hiding parts of the app. "Modular" means arranging and sizing, not toggling features. **(owner)**
- Playing video inside the app. Videos open in the default Windows player, and YouTube opens in the browser. **(owner)**
- Time tracking, reports and charts, rule-based automations (Claude covers automation), calendar or timeline views, card relationships, templates, and wiki-links. **(owner chose version 1 without these)**
- A system tray icon and minimize-to-tray. **(call; see §13)**
- macOS and Linux. Windows 10/11 only. **(call: owner is on Windows; nothing should be Windows-only except notifications and the config paths)**

**Anti-goals** (would make it a failure even if it "works")
- Claude silently destroying or rewriting data. Every Claude change is logged, attributed and undoable.
- Opening a doc in the editor and saving it mangles Markdown that an engineer hand-wrote. Round-trips must be lossless for anything the editor doesn't understand (§7.4).
- "Set it up for me" in Connect Claude wiping out the user's other MCP servers (§8.4).
- Janky or laggy interaction. Drag-and-drop and animations are the core feel. **(owner)**
- A docs editor that shows Markdown syntax to non-engineers. **(owner)**

## 3. Constraints

- **Language and UI:** Rust with **Iced, pinned to `iced = "=0.14.0"`** (current release, verified with `cargo search` on 2026-12-11). Stick to this one version for the whole build. **(owner: "stick to one version that works well")**. Rust 1.99 is installed, and Iced needs 1.88 or newer.
- **No web tech** in the app: no Tauri, no webview, no HTML rendering. **(owner)**
- **MCP:** the official Rust SDK `rmcp` (3.13.0 current). The stdio transport is what local clients spawn.
- **File watching:** `notify` (9.0.0 current), plus debouncing.
- **Platform:** Windows 10 (19045) and later.

## 4. Approaches considered

### 4.1 App platform
| Option | Trade-off | Outcome |
|---|---|---|
| Browser page + localStorage | Smallest build, but Claude can't reach browser storage, and the owner rejected web tech | Rejected |
| Tauri/Electron | Easy UI, but it's web tech | Rejected **(owner)** |
| Rust + egui | Built-in drag-and-drop and the least effort, but the owner dislikes its redraw-every-frame model | Rejected **(owner)** |
| Rust + Slint | Polished, but a second markup language | Not chosen |
| **Rust + Iced** | Elm-style, retained, good renderer. Drag-and-drop and rich text must be hand-built | **Chosen (owner)** |
| Terminal UI (ratatui) | Smallest native option, but no mouse dragging | Not chosen |

### 4.2 How Claude reaches the data
| Option | Trade-off | Outcome |
|---|---|---|
| Markdown board file Claude Code edits directly, no MCP | Zero server, but Claude Desktop and other clients can't use it, and there's no access control | Rejected |
| Separate MCP server program | Two binaries to ship and keep in sync | Not chosen |
| **Same binary, `kanban mcp` subcommand (stdio)** | One install, shared core code. Two processes then share the files on disk (§6.4) | **Chosen (call, owner-approved in the design walkthrough)** |
| MCP server inside the running GUI (local HTTP/SSE) | Claude works only while the app is open, and needs a port and auth | Not chosen. Could be added later for live sync |

### 4.3 Docs editor
| Option | Trade-off | Outcome |
|---|---|---|
| Markdown source plus preview pane | Cheap, but shows syntax, which the owner rejected for non-engineers | Rejected **(owner)** |
| Preview by default with an Edit toggle to source | Cheaper, but still shows syntax when editing | Not chosen |
| **Block editor (Notion-style): each paragraph, heading, list item, callout, code block or media item is a block, edited in place** | The most work. Iced has no rich-text editor, so text blocks use a custom widget built on cosmic-text (§7.4). Matches the requirement | **Chosen (owner requirement)** |

### 4.4 Inline bold and italic editing
| Option | Trade-off | Outcome |
|---|---|---|
| Ready-made Iced rich-text editor | None exists for Iced 0.14 (frostmark is a read-only viewer for 0.13) | Not available |
| Web editor (TipTap, Quill) in a webview | Fastest to polish, but it's web tech | Rejected **(owner rule)** |
| Whole-block styles only in v1, with inline formatting in v1.1 | Smallest, but business users can't bold a word | Not chosen |
| **Custom Iced widget around cosmic-text's `Editor`** (the engine Iced already uses for text), with per-span attributes for bold, italic, inline code and links | A medium job: a widget wrapper, not a text engine from scratch. Selection, caret, clipboard and shaping come from cosmic-text | **Chosen (owner)** |

## 5. Look and feel

### 5.1 Visual language (owner chose "Midnight")
Default theme tokens: `bg #0f1117`, `side #0b0d12`, `panel #151925`, `card #1e2333`, `line #262c40`, `accent #7c6cf6`, text `#e6e8ee`, muted `#6b7186`. Hover, selected and soft-accent shades are derived by mixing these (see the `:root` block in the prototype). Corner radii: cards 9 px, columns 12 px, pills fully rounded. Font: Segoe UI (Windows system font), base 13 px.

**Colors.** Wherever a color is chosen (columns, cards, priorities, types, tags, accent), the user sees a quick palette **plus a full color picker** **(owner)**:
- **Quick palette:** 9 entries: violet `#a78bfa`, blue `#60a5fa`, cyan `#22d3ee`, green `#34d399`, yellow `#facc15`, orange `#fb923c`, red `#f87171`, pink `#f472b6`, slate `#94a3b8`. **(call: palette size and values)**
- **Full picker:** a saturation/brightness square, a hue slider, a hex input (`#rrggbb`), the 8 most recently used custom colors, and a live preview of the item being colored. Iced has no built-in picker, so it's built with `canvas`. A third-party picker crate is only acceptable if it supports iced 0.14.0 exactly. **(call)**
- A stored color is either a palette name or a `#rrggbb` string.

**Icons** **(owner)**: wherever an icon is chosen (types, boards, columns), the user picks from a **built-in library** or **their own uploaded icons**.
- **Built-in library:** a bundled open-licence icon set (for example Lucide or Phosphor, MIT) of a few hundred icons, searchable by name, and tintable with the item's color. **(call: set and size)**
- **Upload:** PNG, SVG, ICO or JPG, square-cropped and scaled to 64 px for raster files. Uploads are copied into `<data>/icons/` and appear in a "My icons" tab of the picker, where they can be deleted. If an icon in use is deleted, items fall back to no icon.

Themes shipped: **Midnight, Nord, Forest, Ember** (token values are in the prototype's `THEMES`), plus an accent override. All four are dark. **(call: no light theme in v1; trivial to add since everything is tokens)**

### 5.2 Motion (owner: "animated, UI/UX friendly")
All motion is short (150–260 ms), eases out (`cubic-bezier(.2,.8,.2,1)`), and never blocks input. Preferences → Animations off disables all of it.
- **Drag a card:** after 5 px of movement the card lifts (scale 1.03, rotate −2.5°, deep shadow, accent outline) and follows the pointer. A dashed **slot** appears where it would land, and other cards **slide** out of the way (FLIP-style: animate from old position to new). On drop the card glides into the slot in about 180 ms.
- **Claude changes something:** the card glides to its new place, gets a violet glow for about 1.1 s, and shows a small "Claude" tag. A toast describes the change and offers **Undo**.
- **Column reorder:** columns slide to their new positions (260 ms).
- Switching boards or tabs fades the view (about 220 ms). Modals and popovers fade and scale in. WIP counters "nudge" when they go over the limit.

### 5.3 Interaction rules
- Everything is doable by keyboard: arrows select a card, Shift+arrows move it, Enter edits, N adds a new card, Del deletes, `/` or Ctrl+F searches, Ctrl+Z undoes, Esc closes or cancels.
- Click a card to edit it. Double-click a column, board or title name to rename it inline.
- Destructive actions never use a confirm dialog. They act immediately and show an **Undo** toast. Deleting a priority, type or tag that cards still use asks inline first ("used by 3 cards"). **(call)**

## 6. Data and storage

### 6.1 Principles
- Plain files that other tools can open, in an Obsidian-style folder. **(owner)**
- Every save is atomic (write a temp file, then rename over the original), and the previous version is kept as `*.bak`. **(owner-approved early)**
- The GUI never holds unsaved changes. Each user action is saved immediately. **(call: this keeps syncing with the MCP process simple, §6.4)**

### 6.2 Folder layout **(call)**
Default data folder `%APPDATA%\Kanban\`, which can be changed in Preferences (for example to a folder inside a project repo).
```
<data>/
  boards.json                 # board order + ids
  boards/<board-id>/
    board.json                # name, columns (with cards), settings, layout, WIP limits
    archive.json              # archived cards
    activity.jsonl            # append-only activity log
    docs/<Page Title>.md      # one file per page
    attachments/<file>        # images, videos, audio, pasted screenshots
  icons/<id>.<ext>            # user-uploaded icons (shared by all boards)
  sounds/<id>.<ext>           # user-uploaded notification sounds
<%APPDATA%\Kanban\prefs.json> # app preferences + MCP access settings (always here, not in the data folder)
```
Board ids are stable short ids, and folder names use the id, not the name, so renames don't move files. Doc file names follow the page title. Renaming a page renames the file, and a name collision gets a " (2)" suffix.

### 6.3 Model (what `board.json` holds)
- **Board:** id, name, `settings { priorities[], types[], tags[] }`, `layout { mode: row|wrap|stack, per_row: 2..6, card_width: s|m|l|xl, card_height: compact|comfortable|tall }`, `columns[]`.
- **Color** values are a palette name or `#rrggbb`. **Icon** values are `builtin:<name>` or `custom:<id>`. Boards and columns also have an optional icon.
- **Priority:** id, name, color, order (list order = importance). **Type:** id, name, color, icon. **Tag:** id, name, color. All are user-defined per board. A new board starts from a preset: **Software, Personal or Simple**, with Software as the default. **(owner: user-defined; call: presets)**
- **Column:** id, name, color, `wip_limit: Option<u32>`, `cards[]` (order = display order).
- **Card:** id, title, description (plain text with inline `` `code` ``), `type: Option<id>`, `priority: Option<id>`, `tags: [id]`, `color: Option<palette>`, `due: Option<date>`, `checklist [{text, done}]`, `comments [{author: user|claude, text, at}]`, `linked_doc: Option<page>`, `last_moved_by: user|claude`, created and updated times.
- Comment text may contain ```` ```lang ```` fenced code blocks and inline code, rendered as snippets (§7.5).
- **Archived card:** the card plus `archived_at` and `from_column` (name and id).
- **Activity entry:** `{id, at, by: user|claude, write_id, text, card_id?, kind, op, inverse}`, one JSON object per line (`op`/`inverse` are the serialized ops, §6.5).

### 6.4 Two processes, one set of files
The GUI and `kanban mcp` (spawned by Claude) both read and write the same files.
- Every write is a **read-modify-write under the board's exclusive lock** (see `board.lock` below; an `fd-lock`-style advisory lock), then an atomic rename.
- The GUI watches the data folder (`notify`, debounced about 200 ms) and reloads a board when its files change on disk. If a drag or inline edit is in progress, the reload waits until it ends, then the UI re-applies the change on top of the fresh data.
- Changes from outside are diffed against the GUI's in-memory state. Cards that moved or changed get Claude's glide and glow treatment, and the change is undoable from its Activity entry or the toast (§6.5).
- Activity is appended by whichever process makes the change.
- **One lock per board** (a `board.lock` file in the board folder) covers every file in that board: `board.json`, `archive.json`, `activity.jsonl` and docs. A top-level `boards.lock` covers `boards.json`. Operations that touch several files (archive, restore, create board) hold the lock for the whole operation. **(call)**
- **Who changed it:** a change counts as Claude's only when the MCP process wrote it (it stamps an activity entry with `by: claude` and a write id). Any other change on disk (a git pull, a sync client, a hand edit) is reloaded and shown as **"Changed outside the app"**, in neutral grey, with no Claude glow. **(call)**
- **Synced folders** (OneDrive, Dropbox) and network drives aren't supported as the data folder in v1, because they break locks and atomic renames. Choosing one in Preferences shows a warning. A git repo folder is fine. **(call)**
- **Doc conflicts:** if Claude writes a page while the user has unsaved typing in it, the user's text is never dropped. The editor keeps it and shows a bar: "Claude changed this page. **Show Claude's version** / **Keep mine**". Keep mine saves over it, and Claude's version stays reachable through undo or activity. **(call)**

### 6.5 Undo
**(owner: undo from history, surviving restarts)**
- Every `core` op returns its **inverse op** along with its activity entry, and both are written to `activity.jsonl` (for example, `move_card A from col1 pos 2 → col3 pos 0` is stored with its inverse `move_card A back to col1 pos 2`). This applies to the GUI and to Claude alike, so a change Claude made while the app was closed can still be undone after a restart.
- **Each Activity entry has an Undo button.** It applies only that entry's inverse, so later changes by you or Claude are kept. If the inverse no longer applies cleanly (for example, the card was since deleted, or the column is gone), undo does the closest safe thing (restores to the first column) or says why it can't, and **never** overwrites unrelated later changes.
- **Ctrl+Z** undoes your own most recent change, and **Ctrl+Shift+Z** redoes it. The Claude toast's Undo button undoes that Claude change.
- Undo itself is logged as an activity entry, so it can be undone.
- Covers cards, columns, board settings, layout, archive/restore, board create/rename, and doc writes (the inverse of a doc write is the previous page text, stored alongside it). Deleting a board moves it to the Recycle Bin, and its undo restores it from there while the bin still holds it. "Delete forever" in Archive can't be undone, and it asks first.
- Activity history is kept for 90 days or 5,000 entries per board, whichever is larger, and older entries are trimmed together with their inverses. **(call)**

## 7. Features (version 1)

### 7.1 Board, columns, cards
- Several boards in a sidebar, reordered by dragging. **(owner)** Add, rename (double-click) and delete boards. Deleting a board moves its folder to the Recycle Bin. **(call)**
- Columns: add, rename, recolor (click the color dot), reorder by dragging the header **(owner)**, set a WIP limit, "Archive all cards", and delete (only when empty).
- Cards: drag within and between columns, with the animations in §5.2. The card face shows the type icon, title, a description excerpt, a priority stripe on the left edge and a label, tag chips, a due chip (yellow within 2 days, red when overdue), comment count, a linked-doc icon, checklist progress, and the "Claude" tag.
- Card editor (modal): title, type, priority, tags (each with **"+ New…" inline creation**), card color, due date, description, linked doc page, checklist, comments, this card's history, and Archive, Delete, Cancel and Save.

### 7.2 Customization **(owner: "fully customizable… fully modular and flexible")**
- **Board settings:** tabs for Priorities, Types and Tags. Each row has a drag handle to reorder, a color chip that opens the palette and full color picker (§5.1) (types also get an icon chip that opens the icon picker: built-in or uploaded), an inline-editable name, a usage count, and delete (asks first if the entry is in use). Add one by typing a name and pressing Enter. "Start over from a preset" offers Software, Personal and Simple.
- **Layout per board** (▦ Layout menu): arrangement **One row / Rows (2–6 columns per row) / Stacked** (each column is a full-width band with cards in a grid), **card width** Narrow, Normal, Wide or Extra wide (220/276/360/460 px), and **card height** Compact (title and chips), Comfortable, or Tall (4-line description). Swimlanes always use one-row arrangement. **(owner)**
- **Preferences** (app-wide): theme, accent color (palette or full picker), text size (12, 13 or 15), animations on/off, sounds (on/off, volume, and per-event: card moved, card reaches the last column, Claude changed something, notification arrived; **each event can use a built-in sound or one the user uploads** **(owner)**, with a ▶ preview), Windows notifications (per event: due tomorrow or overdue, Claude changed something, WIP limit exceeded, plus quiet hours and a test button), and the data folder location. **(owner: sounds and notifications; call: the exact event list)**

### 7.3 Organizing **(owner chose all of these for v1)**
- **Search** across title, description, comments and tag names, with match highlighting and a "Showing N of M" count.
- **Filters:** priority, type, tag (each multi-select with a "none" option), due date (overdue, next 7 days, no date), and "Touched by Claude". Columns whose cards are all hidden say so.
- **Swimlanes:** group rows by priority, type or first tag, with collapsible rows. Dropping a card into another lane changes that field. **(owner wanted to "see what it looks like"; the prototype showed it and it's in the v1 list they approved)**
- **WIP limits:** the counter shows `n / limit`, turns yellow at the limit and red over it, the column shows a warning line, and a toast plus an optional notification fire when the limit is exceeded. Moving a card into a full column is **allowed** (soft limit). **(call)**
- **Archive:** a tab per board that's searchable, with Restore (back to the original column, or the first column if that's gone) and Delete forever.
- **Activity:** a slide-out panel listing every change by you or Claude, newest first. Clicking an entry opens its card. It has an Undo button showing the last action.

### 7.4 Docs **(owner)**
- Each board has a **Docs** tab: a page list, a "Files" list (attachments, each removable), and an editor.
- The editor looks and behaves like a normal document, with no visible Markdown. The page title is at the top. Blocks: Text, Heading, Subheading, Bullet list, Callout (Warning, Tip, Note, Danger), Code snippet, Code file, Divider, Image, Video (local), YouTube, **Audio** **(owner)**.
- **Audio block:** upload or drop a WAV, MP3, OGG or FLAC file. It's copied into `attachments/` and shown as an in-page player with play/pause, a seek bar, elapsed/total time and the file name. Playback uses the same audio engine as notification sounds (`rodio`), and only one clip plays at a time. Stored as `![[clip.mp3]]`.
- Ways to add blocks: a toolbar (style dropdown, **B**, *I*, inline code, + Insert), a `/` menu on an empty line, Enter for a new block (continues a list), Backspace on an empty block (converts it to text, then removes it), and Markdown shortcuts for engineers (`# `, `## `, `- `, `> `, ```` ``` ````).
- Images: paste or drop them. They're copied into `attachments/` and embedded. Local videos show as a card that opens in the default Windows player. **YouTube links show as a card that opens in the browser.** **(owner)** Whether to fetch the YouTube thumbnail over the network is a **(call: yes, cached in `attachments/.thumbs/`, with a fallback card offline)**.
- **Storage is Markdown, Obsidian-compatible** **(owner)**: `![[file.png]]` embeds, `> [!warning] Title` callouts, fenced code with a language (```` ```powershell title="install-dev.ps1" ```` for code files), and a bare YouTube URL on its own line.
- **Lossless round-trip (anti-goal guard):** Markdown the block editor doesn't model (tables, HTML, footnotes, nested lists deeper than it supports, and so on) is kept as an opaque **"Markdown" block** that's shown read-only and written back byte-for-byte. Saving a page someone edited by hand must not change any part of it the user didn't touch.
- **Inline formatting (owner):** text blocks (Text, Heading, list item, callout body) are edited in a **custom Iced widget built on cosmic-text's `Editor`** with per-span attributes, so you see **bold**, *italic*, `inline code` and links as you type. Select text and press B/I/`</>` in the toolbar, or Ctrl+B / Ctrl+I / Ctrl+E. Ctrl+K adds a link. Typing `**word**` or `*word*` also converts it. Stored as normal Markdown emphasis.
  - The widget handles: caret and selection (mouse and Shift+arrows), word and line jumps, clipboard (rich paste is reduced to these four styles), IME input, undo inside the block, and Up/Down or Backspace/Enter crossing into neighbouring blocks.
  - **First task of stage 6** is a spike confirming how Iced 0.14 exposes cosmic-text (through `iced_graphics`/`iced_wgpu`, or by laying out with cosmic-text directly and drawing through a custom widget). If the spike shows it isn't workable, stop and come back to the owner before falling back to whole-block styles.
- Pages autosave (debounced about 500 ms after typing stops).

### 7.5 Code snippets **(owner)**
Snippets appear in docs and in card comments, and look the same in both:
- A header with the language (auto-detected and changeable in docs), the file name for code files, a line count, and **Copy**.
- Line numbers, syntax coloring (PowerShell, Bash, Git, Rust, JSON, Python, JavaScript, SQL, YAML, plain text), and horizontal scroll. Snippets over 20 lines collapse behind "Show all N lines".
- **Pasting** multi-line text into a doc's text line turns it into a snippet. Pasting multi-line text into a comment wraps it in a fence automatically. Comments have a `</>` button, Enter posts, and Shift+Enter (or Enter inside an open fence) adds a new line.
- **Code file:** Insert → Code file, or drop a `.ps1`, `.sh`, `.rs`, `.json`, `.py` or other text file onto a page, saves the whole file as a named code block. **(owner: "paste in full scripts or whole files")**
- Highlighting: Iced `text_editor` with the `highlighter` feature (syntect) where available. The language list above must at least be covered. **(call)**

### 7.6 Claude (MCP) **(owner)**
See §8.

### 7.7 Desktop integration **(owner)**
- **Windows notifications:** native toasts (Action Center), for the events in §7.2, honoring quiet hours. The due check runs at startup and then hourly. **(call: cadence)**
- **Sounds:** short bundled sounds, or user-uploaded WAV/MP3/OGG/FLAC files (copied into `<data>/sounds/`; clips longer than 10 s are cut off with a fade, rather than refused), played with `rodio` at the chosen volume. If an uploaded file is missing or can't be decoded, the event falls back to the built-in sound and the error shows once in Preferences. Windows toasts are shown silently when the app plays its own sound, so you never hear two. **(owner: custom sounds; call: crate, 10 s cap, fallback)**

## 8. Claude / MCP

### 8.1 Server
`kanban.exe mcp` runs a stdio MCP server (rmcp) with no window. It uses the same core library as the GUI, so every tool is the same operation the UI performs, writes the same activity entries (`by: claude`), and honors the same locking.

### 8.2 Tools **(owner: "updating boards, project boards, cards, moving cards"; call: exact list)**
Read: `list_boards`, `get_board` (columns, cards, settings), `get_card`, `search_cards` (same filters as the UI), `list_archive`, `list_docs`, `read_doc` (returns Markdown).
Write: `create_board`, `rename_board`, `add_column`, `rename_column`, `move_column`, `set_wip_limit`, `create_card`, `update_card` (any field), `move_card` (column + position), `add_comment`, `archive_card`, `restore_card`, `add_priority|type|tag`, `update_priority|type|tag`, `write_doc` (whole page as Markdown), `append_to_doc`.
Delete: `delete_card`, `delete_column`, `delete_board`, `delete_doc`, `delete_priority|type|tag`.
Cards, columns and entries are addressed by id. Name lookups are accepted where they're unambiguous. Tool results are concise JSON.

### 8.3 Access control (Connect Claude window, stored in prefs)
- **Level:** *Read only* (read tools only), *Edit, but never delete* (no delete tools, but archive is allowed), or *Full access*. The default is **Edit, but never delete**. **(call)**
- **Visible boards:** a checklist, with all boards visible by default. Hidden boards don't exist as far as the MCP server is concerned.
- Tools the level forbids are **not listed** to the client at all, rather than listed and then refused. **(call)**

### 8.4 Connect Claude window **(owner: "MCP menu so that it's easier for people to connect")**
Opened from the "Claude connected" pill or the sidebar.
- **Status:** whether the server has been run and which clients have connected recently, plus the last request time. The MCP process writes a small heartbeat file in the data folder, and the GUI reads it. **Test connection** spawns `kanban mcp` and does an MCP `initialize` + `tools/list` round-trip.
- **Claude Desktop tab:** **Set it up for me** edits `%APPDATA%\Claude\claude_desktop_config.json`:
  - Find the config for **both** Claude Desktop installs: the standard one at `%APPDATA%\Claude\` and the Microsoft Store one under `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude\`. Set up every install found, and say which. **(call)**
  - Read and parse the existing file. If it's missing, create `{ "mcpServers": {} }`. **If it doesn't parse, refuse** and show the JSON for manual pasting.
  - Write a backup to `claude_desktop_config.json.bak` first.
  - Add or replace only `mcpServers.kanban`, with every other key preserved, and the formatting preserved as far as practical.
  - Write atomically, then tell the user to restart Claude Desktop. The JSON is also shown for manual setup.
- **Claude Code tab:** the copyable command `claude mcp add kanban --scope user -- "<exe path>" mcp`, plus `claude mcp list` to verify.
- **Other apps tab:** the command and argument, and a generic `mcpServers` JSON snippet.
- **Access section** as in §8.3.
- The executable path shown is the real installed path of the running exe.

## 9. Architecture **(call; builder may restructure)**
- One Cargo workspace producing one binary, `kanban.exe`. Suggested crates:
  - `core`: the model, ops (every mutation, returning activity entries), storage (lock, atomic write, `.bak`), Markdown parse and serialize for docs, and search and filter.
  - `mcp`: the rmcp server over `core`.
  - `app`: the Iced UI.
  - `main`: dispatches between the GUI and the `mcp` subcommand.
- The UI never mutates the model directly. It calls `core` ops, which keeps the GUI and Claude behaving the same.
- Animations: Iced 0.14's animation support if it covers interpolating positions; otherwise a `window::frames()` subscription driving the app's own tweens (store from→to and start time per animating card or column). Verify in stage 2.
- Drag-and-drop: implemented in the app (mouse_area or a custom widget). Iced has no built-in drag-and-drop between containers.

## 10. Build order (each stage ends with a working app)
1. **Core and storage:** model, ops, locking, atomic save and backup, activity log, tests.
2. **Board UI:** sidebar, columns and cards, drag-and-drop with animations, card editor, board settings (with the color picker and the built-in and uploaded icon picker), column and board reorder, undo.
3. **Claude:** the `kanban mcp` server, all tools, access levels, file-watch reload with Claude highlighting, and the Connect Claude window with safe config merge.
4. **Organizing:** search and filters, WIP limits, archive, activity panel, swimlanes.
5. **Customization:** layouts and card sizes, Preferences (themes, accent, text size, animations), data-folder choice.
6. **Docs:** the block editor, Markdown round-trip, attachments, code snippets and code files, video and YouTube cards, audio blocks, and snippets in comments.
7. **Desktop:** Windows notifications, sounds (built-in and uploaded), quiet hours.

Stages 1–3 make a useful board that Claude can drive. Docs (stage 6) is the largest and riskiest piece and comes after the board is solid.

## 11. Testing
- `core`: unit tests for every op (including moves across columns and lanes, WIP, archive and restore, deleting a priority, type or tag in use), undo, and search and filters.
- Storage: atomic-write and backup behaviour, two-process contention (two writers in a loop must never lose or corrupt data), and reload diffing.
- Docs: Markdown parse→serialize round-trip tests, including hand-written files with unsupported constructs (must be byte-identical when untouched).
- MCP: tool tests through an in-process client, plus access-level filtering.
- Claude Desktop config merge: missing file, empty, other servers present, existing `kanban` entry, invalid JSON (must refuse and not touch the file).
- UI: manual checklist against the prototype's behaviours, especially drag-and-drop in all three layouts and in swimlanes.

## 12. Risks
| Risk | Mitigation |
|---|---|
| The block docs editor in Iced is large (no rich-text editor; caret movement between blocks, inline bold and italic) | Build it last. Open stage 6 with the cosmic-text spike, then build blocks, then inline formatting. The opaque Markdown block keeps data safe even if the editor is limited |
| Drag animations and smooth FLIP-style slides in Iced | Prototype in stage 2 before building the rest of the UI. Fall back to frame-driven tweening |
| Two processes writing the same files | Lock plus atomic rename plus contention tests. The GUI never holds unsaved state |
| Markdown round-trip losing hand edits | Opaque blocks plus byte-identical tests |
| Iced API differences from online examples | Pinned to 0.14.0. Use the 0.14 docs and examples only |
| Custom color picker and icon picker are extra hand-built widgets | Build them once as shared components in stage 2 and reuse them everywhere |
| Uploaded files (icons, sounds, audio) can be large or malformed | Validate on import: size caps (icons 2 MB, sounds 10 MB, doc media 200 MB), decode check, and reject with a clear message. Never crash on a bad file |

## 13. Calls made while writing (please check)
1. Default data folder `%APPDATA%\Kanban\`, changeable, with one folder per board containing `board.json`, `archive.json`, `activity.jsonl`, `docs/` and `attachments/`.
2. The GUI saves on every action. Undo history is kept for 90 days or 5,000 entries per board.
3. WIP limits are soft: you can exceed them, and it warns.
4. Default Claude access is **Edit, but never delete**. Forbidden tools are hidden from the client.
5. YouTube thumbnails are fetched from YouTube and cached. This is the only network access the app makes.
6. No tray icon in v1. Notifications still arrive while the window is minimized.
7. Dark themes only in v1 (Midnight, Nord, Forest, Ember).
8. Card descriptions are plain text with inline code, not full rich text (docs carry the rich content).
9. Deleting a board sends its folder to the Recycle Bin.
10. Windows only.
11. Color picker is hand-built (canvas): an SV square, a hue slider, hex input and 8 recent colors.
12. Built-in icons come from a bundled MIT set (Lucide or Phosphor). Uploaded icons are shared by all boards.
13. Uploaded sounds are capped at 10 s of playback, with a fallback to the built-in sound if a file breaks. Doc audio plays in-app, one clip at a time.
14. Import size caps: icons 2 MB, sounds 10 MB, doc media 200 MB.

## 14. Left to the builder
Crate choices for locking, notifications, tray (if added later) and syntax highlighting; exact id format; internal module structure; how drag-and-drop is implemented within Iced; icon set source (must be bundled, with no network); sound assets; exact debounce timings within the ranges given; installer and packaging.
