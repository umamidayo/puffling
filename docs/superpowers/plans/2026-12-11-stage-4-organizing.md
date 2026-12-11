# Stage 4: Organizing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Search and filters, swimlanes, WIP warnings, an Archive tab and an Activity panel on the board, so a full board stays easy to work with.

**Architecture:** Matching, lane grouping and "can this entry be undone" are pure functions in `kanban-core`. The GUI keeps filter text, chosen filters, collapsed lanes and the board/archive tab in `App` memory; only the swimlane choice is saved with the board, through the existing `SetLayout` op. The board view hides non-matching cards but keeps every card's **real** index in drag events, so the existing drop logic works unchanged under filters and lanes.

**Tech Stack:** Rust 1.91, iced =0.14.0, kanban-core, jiff.

**Spec:** `docs/superpowers/specs/2026-12-11-kanban-design.md` (§7.3 Organizing, §5.3 interaction rules, §6.5 undo, §11 testing).

## Global Constraints

- Rust + iced =0.14.0. No web tech. Midnight theme; animations follow §5.2 and are skipped when animations are off.
- Every board change goes through `Store::execute` with an `Op`, so it's logged and undoable (§6.5). A lane drop is ONE `Op::Batch`, so one Undo reverts it.
- Destructive actions act at once with an Undo toast, except "Delete forever" in Archive, which can't be undone and asks first (§5.3, §6.5).
- `/` or Ctrl+F searches; Esc closes or cancels (§5.3).
- WIP is a soft limit: moving into a full column is allowed (§7.3).
- Search covers title, description, comments and tag names, with match highlighting and "Showing N of M" (§7.3).

## Review Focus

1. **Dragging while a filter hides cards between visible ones.** A drop must land next to the card the user aimed at, by real index, never shifted by hidden cards. → Task 2 test `drop_with_hidden_cards_keeps_real_index`.
2. **Search text with characters whose lowercase changes length** (`İ`, `ẞ`, accented text). Highlighting must not panic or slice inside a character. → Task 1 test `ranges_respect_char_boundaries`.
3. **A filter or lane points at a priority, type or tag that gets deleted** (by the user in Settings or by Claude). The filter must not keep hiding every card with no visible chip to clear it. → Task 3 test `deleted_entry_leaves_filter`.
4. **An Activity entry whose card is gone** (deleted or archived since). Clicking it must not open an empty editor or crash. → Task 6 test `activity_click_on_missing_card_is_harmless`.
5. **Dropping a multi-tag card into the "No tag" lane.** It clears the tags, and one Undo brings all of them back. → Task 8 test `drop_into_no_tag_lane_clears_and_undo_restores`.

---

### Task 1: Core: search text, highlight ranges, lanes, undoability

**Files:**
- Modify: `crates/kanban-core/src/search.rs`, `crates/kanban-core/src/model.rs` (Layout), `crates/kanban-core/src/undo.rs`, `crates/kanban/src/mcp/tools.rs` (the one `matches` caller)
- Create: `crates/kanban-core/src/lanes.rs`; add `pub mod lanes;` to `lib.rs`

**Interfaces:**
- Produces:
  - `search::matches(card: &Card, settings: &Settings, f: &Filter, today: Date) -> bool` (the text now also matches comment text and the card's tag names)
  - `search::find_ranges(haystack: &str, needle: &str) -> Vec<std::ops::Range<usize>>`
  - `search::Filter::is_active(&self) -> bool`
  - `model::LaneBy { Priority, Type, Tag }` (serde lowercase) and `Layout.swimlanes: Option<LaneBy>` with `#[serde(default)]`
  - `lanes::Lane { key: Option<String>, name: String }`
  - `lanes::lanes(settings: &Settings, by: LaneBy) -> Vec<Lane>`: entries in settings order, then the `None` lane named "No priority" / "No type" / "No tag"
  - `lanes::lane_of(card: &Card, by: LaneBy) -> Option<&String>`: priority, type, or first tag
  - `lanes::lane_patch(card: &Card, by: LaneBy, key: Option<&str>) -> CardPatch`. Tag: `Some(t)` makes `t` the first tag and keeps the others in order without duplicates; `None` clears all tags.
  - `undo::can_undo(entries: &[ActivityEntry], entry_id: &str) -> bool`, true exactly when `Store::undo` would not refuse it as already undone or not undoable (reuse `check`)

- [ ] **Step 1: Write the failing tests**

```rust
// search.rs tests
#[test] fn text_matches_comments_and_tag_names() {
    // card with comment "ask Dana" and tag id "t1" named "Backend" in settings
    assert!(matches(&c, &s, &Filter { text: Some("dana".into()), ..Default::default() }, today));
    assert!(matches(&c, &s, &Filter { text: Some("backend".into()), ..Default::default() }, today));
    assert!(!matches(&c, &s, &Filter { text: Some("frontend".into()), ..Default::default() }, today));
}
#[test] fn ranges_case_insensitive() { assert_eq!(find_ranges("Fix login, LOGIN page", "login"), vec![4..9, 11..16]); }
#[test] fn ranges_respect_char_boundaries() {
    for (h, n) in [("İstanbul", "i"), ("Straẞe", "ß"), ("café Café", "CAFÉ"), ("", "x"), ("abc", "")] {
        for r in find_ranges(h, n) { assert!(h.is_char_boundary(r.start) && h.is_char_boundary(r.end)); }
    }
    assert_eq!(find_ranges("café Café", "CAFÉ").len(), 2);
    assert!(find_ranges("abc", "").is_empty());
}
#[test] fn is_active() {
    assert!(!Filter::default().is_active());
    assert!(!Filter { text: Some("  ".into()), ..Default::default() }.is_active()); // blank text isn't a filter
    assert!(Filter { touched_by_claude: true, ..Default::default() }.is_active());
}
// lanes.rs tests
#[test] fn lanes_in_settings_order_then_none() { /* Software preset: priorities then "No priority" */ }
#[test] fn tag_patch_moves_tag_first_and_none_clears() {
    // tags [a, b, c]: lane_patch(.., Tag, Some("c")).tags == Some(vec![c, a, b]); Some("z") -> [z, a, b, c]; None -> Some(vec![])
}
#[test] fn old_layout_json_without_swimlanes_loads() { /* {"mode":"row","per_row":3,"card_width":"m","card_height":"comfortable"} parses, swimlanes None */ }
// undo.rs tests
#[test] fn can_undo_tracks_undone() { /* after undoing entry e: can_undo(e)==false, can_undo(the undo entry)==true; unknown id false */ }
```

- [ ] **Step 2: Run** `cargo test -p kanban-core`. Expected: compile errors for the missing items.
- [ ] **Step 3: Implement.** `find_ranges`: walk `haystack.char_indices()`. At each start, compare chars one by one, lowercased (`char::to_lowercase` iterators compared with `eq`), so byte offsets always come from the original string. Ranges don't overlap. Update the MCP `search_cards` caller to pass `&ctx.board.settings`.
- [ ] **Step 4: Run** `cargo test -p kanban-core && cargo test -p kanban mcp`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): richer search, highlight ranges, swimlane lanes, can_undo`

### Task 2: Search box, hidden cards, highlighting

**Files:**
- Modify: `crates/kanban/src/app/mod.rs` (state, messages), `crates/kanban/src/app/board_view.rs` (top bar, columns, card face), `crates/kanban/src/app/keys.rs` (`Action::Search`)

**Interfaces:**
- Consumes: Task 1 `matches`, `find_ranges`, `Filter::is_active`.
- Produces: `App.filter: Filter` (cleared when switching boards); `Message::SearchChanged(String)`; `const SEARCH_ID`; `App::is_visible(&self, card: &Card) -> bool` (filter only; Task 7 adds the lane check in the view); `board_view::shown_counts(app) -> (usize, usize)`.

Rules:
- The top bar gets a search field between the board name and Settings (placeholder "Search cards", 220 px). `/` and Ctrl+F focus it (`keys::map` → `Action::Search`; `/` only when no text field has focus).
- Esc while the search field has text clears it; a second Esc does what Esc does today. Ruling: one Esc means "undo the last narrowing", matching §5.3 "Esc cancels".
- Columns render only visible cards, but every `HoverCard { idx }` and `Item::Card { from_idx }` keeps the card's real index in `col.cards`. A drop gap for real slot `s` is drawn before the first visible card whose real index is `>= s`, or at the end of the column when there is none.
- When a filter is active, the top bar shows "Showing N of M" (muted, 12 px). A column with cards that are all hidden shows "All N cards hidden by the filter" (muted, 12 px) in place of its card list.
- Card title and excerpt highlight `find_ranges` hits with `rich_text` spans: background = accent at 35% alpha, text unchanged.

- [ ] **Step 1: Failing tests** (in the `app` tests module):
  - `search_hides_non_matching_and_counts`: three cards, search "b" → `shown_counts == (1, 3)`.
  - `slash_focuses_search_unless_typing`: `keys::map('/')` gives `Action::Search` normally and `None` while text is focused.
  - `escape_clears_search_first`: with search text, Esc empties `app.filter.text`. Esc again with the card editor open closes it.
  - `drop_with_hidden_cards_keeps_real_index`: column [a, x, b, y, c], search hides x and y. Drag c, hover over b's lower half (real idx 2) and release → order [a, x, b, c, y].
  - `filter_cleared_on_board_switch`.
- [ ] **Step 2: Run** `cargo test -p kanban search drop_with_hidden escape_clears slash_focuses filter_cleared`. Expected: FAIL / compile errors.
- [ ] **Step 3: Implement** per the rules above.
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): search box with highlighting and hidden-card drag`

### Task 3: Filter panel

**Files:**
- Create: `crates/kanban/src/app/filter_bar.rs`
- Modify: `crates/kanban/src/app/mod.rs`, `crates/kanban/src/app/board_view.rs`

**Interfaces:**
- Consumes: `App.filter`, `search::{Filter, DueFilter}`.
- Produces: `filter_bar::Msg { Toggle, Priority(Option<String>), Type(Option<String>), Tag(Option<String>), Due(Option<DueFilter>), Claude, Clear }`, `Message::Filter(filter_bar::Msg)`, `App.filter_open: bool`, `filter_bar::view(app) -> Element`, and `filter_bar::prune(f: &mut Filter, settings: &Settings)`, which drops ids no longer in settings.

Rules:
- A "Filter" button sits next to the search field, with an active count badge when any filter is set. It opens a panel under the top bar: chip groups **Priority**, **Type**, **Tag** (each with every entry plus a "None" chip; multi-select toggles), **Due** (Overdue / Next 7 days / No date; single choice, clicking the active one clears it), a **Touched by Claude** toggle, and **Clear all**. Esc or clicking outside closes the panel.
- `prune` runs wherever `self.ctx` is assigned (own write, disk reload, board switch); Task 4 folds those sites into `set_ctx`. Ruling: a filter on a deleted entry silently drops it, because no chip would be left to clear it.

- [ ] **Step 1: Failing tests:** `priority_chip_toggles_or_within_group`, `none_chip_matches_cards_without`, `due_choice_is_single_and_toggles_off`, `clear_all_resets`, and `deleted_entry_leaves_filter` (filter on tag t; `RemoveEntry` t through the store, then reload → `app.filter.tags` is empty and every card shows).
- [ ] **Step 2: Run** `cargo test -p kanban filter`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): filter panel`

### Task 4: WIP warnings

**Files:**
- Modify: `crates/kanban/src/app/board_view.rs`, `crates/kanban/src/app/mod.rs`

**Interfaces:**
- Consumes: `board_view::wip_state`.
- Produces: `board_view::newly_over(old: &Board, new: &Board) -> Vec<String>`: names of columns (matched by id) that are Over in `new` and not Over in `old`. Also `App::set_ctx(&mut self, ctx: BoardCtx)`, the single place every reload assigns `self.ctx` (the three `self.ctx = Some(..)` sites today). It toasts each newly-over column.

Rules:
- An Over column shows a 2 px red line under its header, plus "N over the limit" (red, 12 px).
- Toast text: `“Doing” is over its WIP limit (5 / 4)`, not an error and with no Undo. It fires for your own moves and for Claude's (the disk reload goes through `set_ctx`), but not when a board is first opened. Ruling: the Windows notification the spec mentions arrives with stage 7's notifications.

- [ ] **Step 1: Failing tests:** `newly_over_only_on_crossing` (3/3→4/3 yes; 4/3→5/3 no; 4/3 with the limit removed no); `move_over_limit_is_allowed_and_toasts`; `opening_board_already_over_is_silent`.
- [ ] **Step 2: Run** `cargo test -p kanban newly_over over_limit already_over`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): WIP warning line and over-limit toast`

### Task 5: Archive tab

**Files:**
- Create: `crates/kanban/src/app/archive_view.rs`
- Modify: `crates/kanban/src/app/mod.rs`, `crates/kanban/src/app/board_view.rs`

**Interfaces:**
- Consumes: `BoardCtx.archive`, `Op::{RestoreCard, PurgeArchived}`, `find_ranges`.
- Produces: `enum BoardTab { Board, Archive }` and `App.tab`; `archive_view::Msg { Restore(String), AskPurge(String), Purge(String), CancelPurge }`; `Message::Archive(archive_view::Msg)`; `Message::Tab(BoardTab)`.

Rules:
- Top bar tabs: "Board" and "Archive (n)". The Archive tab uses the same search field. Its rows are newest first: title (with highlights), "from <column name>", "archived <ago>" (reuse `card_editor::ago`), **Restore** and **Delete forever**.
- Restore runs `RestoreCard { to_column: None, to_index: None }`: back to the original column, or the first if that's gone (core already does this). Toast with Undo.
- Delete forever changes the row inline to "Delete forever? This can't be undone." with **Delete** (red) and **Cancel**. Delete runs `PurgeArchived` and shows a toast without Undo.
- Switching boards returns to the Board tab.

- [ ] **Step 1: Failing tests:** `archive_lists_newest_first_and_searches`, `restore_returns_to_original_column`, `restore_when_column_gone_goes_first`, `purge_asks_then_deletes_without_undo` (AskPurge leaves the card; Purge removes it; the last toast has no undo).
- [ ] **Step 2: Run** `cargo test -p kanban archive restore purge`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): archive tab with restore and delete forever`

### Task 6: Activity panel

**Files:**
- Create: `crates/kanban/src/app/activity_panel.rs`
- Modify: `crates/kanban/src/app/mod.rs`, `crates/kanban/src/app/board_view.rs`, `crates/kanban/src/app/anim.rs`

**Interfaces:**
- Consumes: `undo::can_undo`, `Store::undo`, `Store::last_undoable`, `App::undo_entry`, `App::open_card`.
- Produces: `App.activity_open: bool` and `App.log: Vec<ActivityEntry>` (re-read in `set_ctx`, so it is current after own and Claude writes); `activity_panel::Msg { Toggle, Undo(String), UndoLast, Open(String) }`; `Message::Activity(activity_panel::Msg)`.

Rules:
- An "Activity" button in the top bar toggles a 340 px panel on the right that slides in over 180 ms (instant when animations are off), using the same tween helper as other `anims` slots.
- Rows are newest first: author chip ("You" / "Claude" / "Outside" from `by`), the entry text, "<ago>", and an **Undo** button shown only when `can_undo`. Shortcut: only the newest 300 entries are shown, with a muted "Older entries are in activity.jsonl" line. Upgrade to paging when someone needs more.
- The header has an Undo button labelled with the newest undoable entry by anyone ("Undo: Moved “X” to Done"), disabled when there is none. Ruling: Ctrl+Z stays "your own last change" (§6.5); the panel button is "the last action" of any author.
- Clicking a row with a `card_id` on the board opens that card. A card that's archived switches to the Archive tab. A card that's gone shows the toast "That card no longer exists".

- [ ] **Step 1: Failing tests:** `panel_lists_newest_first`, `row_undo_reverts_that_entry_only`, `undo_last_uses_any_author` (a Claude entry is the newest → it is undone), `activity_click_on_missing_card_is_harmless` (remove the card, click its entry → no modal, a toast), `log_refreshes_after_claude_write`.
- [ ] **Step 2: Run** `cargo test -p kanban activity panel_lists row_undo undo_last log_refreshes`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): activity panel`

### Task 7: Swimlanes view

**Files:**
- Modify: `crates/kanban/src/app/board_view.rs`, `crates/kanban/src/app/mod.rs`

**Interfaces:**
- Consumes: Task 1 `lanes`, `lane_of`, `lane_patch`, `Layout.swimlanes`; Task 2's visible-card rendering.
- Produces: `Message::SetLanes(Option<LaneBy>)` (runs `Op::SetLayout`, so it's undoable and saved); `App.collapsed: HashSet<(String /*board*/, Option<String> /*lane key*/)>` (session only, ruling); `Message::ToggleLane(Option<String>)`.

Rules:
- A "Lanes" dropdown in the top bar offers None / Priority / Type / Tag.
- With lanes on, column headers (with the menu, WIP counter and warning line) render once, in a row at the top. Below them, one row per lane: a header (chevron, lane name, card count), then a cell per column with that lane's visible cards. A collapsed lane shows only its header. Lanes with no cards still show, so cards can be dropped into them.
- "+ Add card" appears in each cell. The new card gets that lane's value (`Op::Batch [AddCard, UpdateCard lane_patch]`, one undo).
- Layout modes other than Row aren't built yet (stage 5), so lanes always lay columns out in a row.

- [ ] **Step 1: Failing tests:** `lanes_group_cards_by_priority`, `set_lanes_is_saved_and_undoable`, `collapse_hides_lane_cards`, `add_card_in_lane_sets_field`.
- [ ] **Step 2: Run** `cargo test -p kanban lanes collapse add_card_in_lane`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): swimlanes`

### Task 8: Dragging between lanes, then the manual check

**Files:**
- Modify: `crates/kanban/src/app/drag.rs`, `crates/kanban/src/app/board_view.rs`, `crates/kanban/src/app/mod.rs`

**Interfaces:**
- Consumes: Task 7's lane rows.
- Produces: `Event::HoverCard` and `Event::HoverColumnEnd` gain `lane: Option<usize>` (an index into `lanes(..)`); `Target::CardSlot` gains `lane: Option<usize>`. `drop_op` gets the board's `LaneBy` and returns, for a drop into a different lane, `Op::Batch [MoveCard, UpdateCard { patch: lane_patch(..) }]`; otherwise the plain `MoveCard` it returns today. The existing drag tests are updated for the new fields (`lane: None`).

- [ ] **Step 1: Failing tests:** `drop_into_other_lane_moves_and_sets_priority` (one activity entry; one Ctrl+Z restores both column and priority); `drop_into_no_tag_lane_clears_and_undo_restores` (tags [a, b] → [] → Undo → [a, b]); `drop_within_lane_is_plain_move`.
- [ ] **Step 2: Run** `cargo test -p kanban drop_into drop_within`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`. Expected: PASS, no warnings.
- [ ] **Step 5: Commit** `feat(app): drag cards between swimlanes`
- [ ] **Step 6: Manual check** (§11: drag in lanes) on a scratch data folder (`KANBAN_DATA_DIR`), in the background where possible:
  - Search highlights, and "Showing N of M" updates.
  - Filter chips work.
  - A drag with a filter on lands correctly.
  - Lanes by priority: a card dragged across lanes changes priority, and Undo reverts it.
  - The over-limit toast appears.
  - Archive restore and delete-forever confirm work.
  - The Activity panel slides in, and row Undo works.
