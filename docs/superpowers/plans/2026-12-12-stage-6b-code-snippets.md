# Stage 6b: Code Snippets Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Code in doc pages and card comments is coloured, numbered, copyable and collapsible. Pasting a script, or dropping or picking a file, keeps all of it.

**Architecture:** One new app module, `code.rs`, knows the languages: guessing one from text, splitting a line into coloured pieces, and drawing a read-only snippet. The docs editor feeds the same tokenizer to its `text_editor` through a small `Highlighter`. Comments are split into prose and code by the existing `markdown::parse`, so there is no second parser.

**Tech Stack:** Rust, iced =0.14.0, `rfd` (already used). No new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-11-kanban-design.md` (§6.3 comments, §7.4 Docs, §7.5 Code snippets).

## Findings behind this plan (checked 2026-12-12)

- **iced's `highlighter` feature doesn't colour PowerShell or Git.** A spike over all the spec's languages gave one colour for `powershell`, `ps1` and `gitcommit`. iced builds it with the `fancy` regex engine, which leaves PowerShell out. **Ruling:** use our own small tokenizer (comments, strings, numbers, keywords, variables, flags) for every language. The spec marks the highlighter as a "(call)", and PowerShell is the owner's first-named language. Cost: simpler colouring than a full grammar (no special colour for function names).
- **A code block containing a ```` ``` ```` line breaks apart on reopening.** `markdown::render` always writes a three-backtick fence. This is on `main` today. Task 1 fixes it.
- **iced 0.14 draws the caret in the wrong place if an unwrapped editor scrolls sideways by itself** (`iced_graphics/src/text/editor.rs` only subtracts the vertical scroll). So the editor is made as wide as its longest line and sits in a horizontal `scrollable`. Known limit: the view doesn't follow the caret past the right edge.
- **iced calls every editor's key binding on each key press**, focused or not (stage 6a bug). Every new `key_binding` must return `None` unless `k.status` is `Focused`.

## Global Constraints

- Languages, in menu order: PowerShell, Bash, Git, Rust, JSON, Python, JavaScript, SQL, YAML, Plain text.
- Header: language (changeable in docs only), file name for code files, line count, **Copy**.
- Line numbers, colouring, horizontal scroll. Over 20 lines collapses behind "Show all N lines".
- Pasting multi-line text into a doc's text line makes a snippet. Pasting multi-line text into a comment wraps it in a fence.
- Comments: a `</>` button; Enter posts; Shift+Enter, or Enter inside an open fence, adds a line.
- Code file: Insert → Code file, or drop a text file on the page. The whole file is saved as a named code block.
- **Lossless (from 6a):** nothing here may change a block the user didn't touch. Opening, colouring, expanding or copying never marks a page dirty.
- Colours come from the theme palette through `resolve()`; sizes go through `theme::ts()`; code font is `theme::MONO`.

## Review Focus

1. **Code that contains ```` ``` ````** (a pasted README, a script that writes Markdown), in a page or a comment: it must reopen as the same single snippet. → Task 1 `code_containing_fences_round_trips`, Task 5 `pasted_code_with_fences_stays_one_snippet`.
2. **A dropped file that isn't plain UTF-8.** Windows PowerShell's `>` writes UTF-16 with a byte-order mark, which must decode correctly. A picture or program must be refused with a message, not inserted as garbage. → Task 4 `reads_utf8_and_utf16_and_refuses_binary`.
3. **Multi-byte text in code** (é, emoji, Korean): token ranges must fall on character boundaries, or iced panics while drawing. → Task 2 `tokens_are_in_order_and_on_char_boundaries`.
4. **Typing in a snippet as it grows past 20 lines**, or moving into a collapsed one with the arrow keys: it must not fold up under the caret. → Task 3 `editing_never_collapses_a_snippet`.
5. **Opening a page with an untagged or unusually tagged fence** (```` ```ps1 ````, ```` ```toml ````): it must colour sensibly where known, and the tag on disk must not change. → Task 3 `showing_code_never_changes_the_file`.

---

### Task 1: Fences that survive their contents (core)

**Files:**
- Modify: `crates/kanban-core/src/markdown.rs` (`model`, `render`, tests)

**Interfaces:**
- Produces: `render(&Kind::Code{..}, text, &[])` uses a fence one backtick longer than the longest backtick run that starts a line of `text`, and at least three (leading spaces before the run still count). `parse` models such fences as `Kind::Code`.
- Produces: `pub fn fence_open(text: &str) -> bool`: whether `text` ends inside a fenced block that isn't closed yet, using the same `fence_of` / `closes` rules as `parse`.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn code_containing_fences_round_trips() {
    for (text, fence) in [("echo a\n```\necho b", "````"), ("````\nx\n````", "`````"), ("  ```", "````"), ("a ``` b", "```"), ("plain", "```")] {
        let kind = Kind::Code { lang: "bash".into(), file: Some("a.sh".into()) };
        let md = render(&kind, text, &[]);
        assert!(md.starts_with(&format!("{fence}bash title=\"a.sh\"\n")), "{md}");
        let page = parse(&md);
        assert_eq!(page.blocks.len(), 1, "{md}");
        assert_eq!((&page.blocks[0].kind, page.blocks[0].text.as_str()), (&kind, text));
        assert_eq!(serialize(&page), md);
    }
}

#[test]
fn fence_open_follows_the_fence_length() {
    for (text, open) in [("", false), ("hi", false), ("```", true), ("```\nls", true), ("```\nls\n```", false), ("````\n```\nx", true), ("````\n```\n````", false)] {
        assert_eq!(fence_open(text), open, "{text:?}");
    }
}
```

- [ ] **Step 2: Run it.** `cargo test -p kanban-core fence` — Expected: fails to compile (`fence_open`); with a stub returning `false`, both tests FAIL.
- [ ] **Step 3: Implement.** In `model`, accept any backtick fence (`fence_of(first)` with `` ` ``) and strip its `n` backticks to get the info string; `~~~` fences stay opaque. The existing `render(model) == norm` check in `classify` still rejects hand-written fences that are longer than they need to be, so those stay byte-identical as Markdown blocks.
- [ ] **Step 4: Run** `cargo test -p kanban-core` — Expected: all pass, including `untouched_page_is_byte_identical`.
- [ ] **Step 5: Commit** — `fix(core): code blocks may contain fences`

---

### Task 2: Languages and colouring

**Files:**
- Create: `crates/kanban/src/code.rs`
- Modify: `crates/kanban/src/main.rs` (`mod code;`)

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Lang { PowerShell, Bash, Git, Rust, Json, Python, JavaScript, Sql, Yaml, Plain }` with `ALL: [Lang; 10]` (menu order), `Display` (menu names above) and `tag(self) -> &'static str` (`powershell bash git rust json python javascript sql yaml text`).
  - `Lang::from_tag(&str) -> Option<Lang>`, case-insensitive, also taking `ps1 psm1 pwsh`, `sh shell zsh`, `diff`, `rs`, `jsonc`, `py`, `js mjs ts jsx tsx typescript`, `yml`, `txt`. Unknown tags give `None`.
  - `detect(text: &str) -> Lang`, looking at the first 50 lines only.
  - `lang_for(tag: &str, text: &str) -> Lang`: the tag's language; `detect` when the tag is empty; `Plain` when it's unknown.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Tok { Comment, Str, Number, Keyword, Variable, Flag, Added, Removed }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub enum Carry { #[default] None, BlockComment, Quote(&'static str) }` — what a line leaves open for the next.
  - `tokenize(lang: Lang, carry: Carry, line: &str) -> (Vec<(Range<usize>, Tok)>, Carry)`
  - `pub struct CodeHl` implementing iced's `Highlighter` with `Settings = Lang`, `Highlight = Tok`; `pub fn format(&Tok, &Theme) -> highlighter::Format<Font>`.

Token colours: Comment muted, Str green, Number orange, Keyword violet, Variable blue, Flag cyan, Added green, Removed red. Use the names already in `PALETTE`; if one doesn't exist, use the nearest that does.

Language rules:

| Lang | Comment | Block comment / multi-line string | Variable | Flag | Keywords |
|---|---|---|---|---|---|
| PowerShell | `#` | `<# #>`, `@" "@`, `@' '@` | `$name`, `$env:X`, `${x}` | `-Name` after a space | `if else elseif foreach for while function param return try catch finally switch in` and `Verb-Noun` words; case-insensitive |
| Bash | `#` at a word start | — | `$x`, `${x}` | `-x`, `--long` | `if then else elif fi for in do done while case esac function return export local` and `sudo cd echo` |
| Git | `#` at line start | — | — | `-x`, `--long` | `git` and the word after it; `diff`, `index`, `@@` lines. Lines starting `+` are Added, `-` are Removed |
| Rust | `//` | `/* */` | — | — | Rust's keywords. `'a` lifetimes are not strings |
| JSON | — | — | — | — | `true false null`; a string followed by `:` is a Variable |
| Python | `#` | `""" """`, `''' '''` | — | — | Python's keywords, `True False None self` |
| JavaScript | `//` | `/* */`, `` ` ` `` | — | — | JavaScript's keywords |
| SQL | `--` | `/* */` | — | — | common SQL keywords, case-insensitive |
| YAML | `#` at a word start | — | a key before `:` | — | `true false null` |

Backslash escapes inside strings everywhere except PowerShell, which uses a backtick. An unclosed ordinary string ends at the end of the line.

`detect` rules, first match wins: `git ` command, `diff --git` or `@@ ` → Git; a `#!` line naming `python`, `pwsh`, or any other shell; text starting `{` or `[` that `serde_json` accepts → JSON; a `Verb-Noun` word, `$env:`, `param(` or `$x =` → PowerShell; `fn `, `let mut`, `use x::`, `#[` → Rust; `def …:`, `import x` without `;` or quotes, `elif` → Python; `const`/`let`/`function`/`=>`/`require(` → JavaScript; a line starting `select`, `insert into`, `update … set`, `create table`, `delete from` (any case) → SQL; `sudo`, `apt`, `cd`, `export`, `echo`, `npm`, `cargo` or `./` starting a line → Bash; every non-blank line being `key:`, `key: value`, `- item` or a comment, with at least one `key:` → YAML; otherwise Plain.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn detects_common_languages() {
    let cases = [
        ("Get-ChildItem $env:TEMP -Recurse", Lang::PowerShell),
        ("$x = 1\nWrite-Host $x", Lang::PowerShell),
        ("#!/usr/bin/env python\nprint(1)", Lang::Python),
        ("#!/bin/sh\nls", Lang::Bash),
        ("cd src\nnpm install", Lang::Bash),
        ("git checkout -b x\ngit push", Lang::Git),
        ("diff --git a/x b/x\n+new\n-old", Lang::Git),
        ("fn main() {\n    let mut x = 1;\n}", Lang::Rust),
        ("{\"a\": [1, 2]}", Lang::Json),
        ("def f(x):\n    return x", Lang::Python),
        ("const a = () => 1;", Lang::JavaScript),
        ("SELECT * FROM cards WHERE id = 1", Lang::Sql),
        ("name: build\non:\n  - push", Lang::Yaml),
        ("Dear team,\nplease read this.\n", Lang::Plain),
        ("Note: call Sam\nthen go home", Lang::Plain),
        ("", Lang::Plain),
    ];
    for (text, want) in cases { assert_eq!(detect(text), want, "{text}"); }
}

#[test]
fn tags_and_aliases() {
    for l in Lang::ALL { assert_eq!(Lang::from_tag(l.tag()), Some(l)); }
    assert_eq!(Lang::from_tag("PS1"), Some(Lang::PowerShell));
    assert_eq!(Lang::from_tag("toml"), None);
    assert_eq!(lang_for("toml", "git status"), Lang::Plain, "an unknown tag isn't guessed over");
    assert_eq!(lang_for("", "git status"), Lang::Git);
}

/// (text, token) pairs of one line.
fn toks(lang: Lang, line: &str) -> Vec<(&str, Tok)> {
    tokenize(lang, Carry::None, line).0.into_iter().map(|(r, t)| (&line[r], t)).collect()
}

#[test]
fn powershell_tokens() {
    assert_eq!(toks(Lang::PowerShell, "Get-Item $env:TEMP -Force \"a # b\" 42 # hi"), vec![
        ("Get-Item", Tok::Keyword), ("$env:TEMP", Tok::Variable), ("-Force", Tok::Flag),
        ("\"a # b\"", Tok::Str), ("42", Tok::Number), ("# hi", Tok::Comment),
    ]);
}

#[test]
fn other_language_tokens() {
    assert_eq!(toks(Lang::Json, r#"{"a": "b", "n": true}"#), vec![("\"a\"", Tok::Variable), ("\"b\"", Tok::Str), ("\"n\"", Tok::Variable), ("true", Tok::Keyword)]);
    assert_eq!(toks(Lang::Rust, "fn f<'a>() {} // x"), vec![("fn", Tok::Keyword), ("// x", Tok::Comment)]);
    assert_eq!(toks(Lang::Git, "+added"), vec![("+added", Tok::Added)]);
    assert_eq!(toks(Lang::Sql, "select 1 -- x"), vec![("select", Tok::Keyword), ("1", Tok::Number), ("-- x", Tok::Comment)]);
    assert_eq!(toks(Lang::Bash, "echo \"$HOME\" --all"), vec![("echo", Tok::Keyword), ("\"$HOME\"", Tok::Str), ("--all", Tok::Flag)]);
    assert!(toks(Lang::Plain, "if 1 # x").is_empty());
}

#[test]
fn comments_and_strings_carry_over_lines() {
    let (t, c) = tokenize(Lang::PowerShell, Carry::None, "<# start");
    assert_eq!((t, c), (vec![(0..8, Tok::Comment)], Carry::BlockComment));
    let (t, c) = tokenize(Lang::PowerShell, c, "end #> Get-Date");
    assert_eq!((t, c), (vec![(0..6, Tok::Comment), (7..15, Tok::Keyword)], Carry::None));
    assert_eq!(tokenize(Lang::Python, Carry::None, "x = \"\"\"doc").1, Carry::Quote("\"\"\""));
    assert_eq!(tokenize(Lang::Bash, Carry::None, "echo \"open").1, Carry::None, "an ordinary string ends with its line");
}

#[test]
fn tokens_are_in_order_and_on_char_boundaries() {
    let nasty = ["é\"ü", "$é-ñ #한글", "\"한글 😀", "😀'x\\", "-", "$", "`", "<#é", "\\", "/*é", "\"\"\"😀", "@\"é", "1é2", "é: \"😀\"", "+é"];
    for lang in Lang::ALL {
        for carry in [Carry::None, Carry::BlockComment, Carry::Quote("\"\"\"")] {
            for line in nasty {
                let mut last = 0;
                for (r, _) in tokenize(lang, carry, line).0 {
                    assert!(r.start >= last && r.start < r.end && line.get(r.clone()).is_some(), "{lang:?} {carry:?} {line:?} {r:?}");
                    last = r.end;
                }
            }
        }
    }
}

#[test]
fn highlighter_recolours_from_the_changed_line() {
    let mut h = CodeHl::new(&Lang::PowerShell);
    assert_eq!(h.highlight_line("<# a").collect::<Vec<_>>(), vec![(0..4, Tok::Comment)]);
    assert_eq!(h.highlight_line("b").collect::<Vec<_>>(), vec![(0..1, Tok::Comment)]);
    h.change_line(0);
    assert_eq!(h.current_line(), 0);
    assert!(h.highlight_line("a").next().is_none());
    assert!(h.highlight_line("b").next().is_none(), "the comment is no longer open");
}
```

- [ ] **Step 2: Run** `cargo test -p kanban code::` — Expected: fails to compile (nothing defined).
- [ ] **Step 3: Implement.** One scanning loop over `char_indices`, driven by a `const` rules table per language (line comment, block comment, long quotes, keywords, ignore case). `CodeHl` stores the `Carry` at the start of each line already seen; `change_line(n)` truncates that list to `n`, and a new language clears it.
- [ ] **Step 4: Run** `cargo test -p kanban code::` — Expected: 7 passed.
- [ ] **Step 5: Commit** — `feat(app): code languages and colouring`

---

### Task 3: Snippets in doc pages

**Files:**
- Modify: `crates/kanban/src/code.rs` (shared view pieces), `crates/kanban/src/app/docs/editor.rs` (state, messages, code block view), `crates/kanban/src/app/docs/mod.rs` (copy task, undo refocus)

**Interfaces:**
- Consumes: `Lang`, `lang_for`, `tokenize`, `CodeHl`, `format` from Task 2.
- Produces:
  - In `code.rs`: `pub const FOLD: usize = 20;`, `pub fn line_count(text: &str) -> usize`, `pub fn width(text: &str) -> f32` (the longest line's drawn width at the current text size; Consolas advances 0.55 em, non-ASCII counts double, a tab counts 4), and `pub fn read_only<'a, M: Clone + 'a>(text: &'a str, lang: Lang, max_lines: usize) -> Element<'a, M>` (line numbers plus coloured lines in a horizontal scrollable).
  - In `code.rs`: `pub fn header<'a, M: Clone + 'a>(lang: Element<'a, M>, file: Option<&'a str>, lines: usize, copy: M) -> Element<'a, M>`, where `lang` is a `pick_list` in docs and plain text in comments.
  - In `editor.rs`: `Editor.expanded: Vec<bool>`, kept parallel to `contents` by `load`, `insert_block` and `remove_block`; `pub fn collapsed(&self, i: usize) -> bool` (code, over `FOLD` lines, not expanded); `Msg::SetLang(usize, Lang)`, `Msg::Expand(usize, bool)`, `Msg::Copy(usize)`.

- [ ] **Step 1: Write the failing tests** (in `editor.rs`; `code_page(n)` is a test helper returning a page with one ```` ```powershell ```` block of `n` lines `line 1`…)

```rust
#[test]
fn long_code_starts_collapsed_and_expands() {
    let mut e = Editor::load("P", &code_page(21));
    assert!(e.collapsed(0));
    assert!(!Editor::load("P", &code_page(20)).collapsed(0));
    e.update(Msg::Expand(0, true));
    assert!(!e.collapsed(0));
    e.update(Msg::Expand(0, false));
    assert!(e.collapsed(0));
    assert!(e.dirty_at.is_none(), "folding isn't an edit");
}

#[test]
fn editing_never_collapses_a_snippet() {
    let mut e = Editor::load("P", &code_page(20));
    e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
    e.update(Msg::Edit(0, Action::Edit(Edit::Enter)));
    assert_eq!(crate::code::line_count(&e.page.blocks[0].text), 21);
    assert!(!e.collapsed(0), "still open under the caret");
    // Arrowing down into a collapsed snippet opens it.
    let mut e = Editor::load("P", &format!("above\n\n{}", code_page(30)));
    assert_eq!(e.update(Msg::Arrow(0, false)), Some(1));
    assert!(!e.collapsed(1));
}

#[test]
fn expansion_follows_its_block() {
    let mut e = Editor::load("P", &format!("above\n\n{}", code_page(30)));
    e.update(Msg::Expand(1, true));
    e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
    e.update(Msg::Enter(0));
    assert_eq!(e.expanded.len(), e.page.blocks.len());
    assert!(!e.collapsed(2), "moved down one with its block");
}

#[test]
fn showing_code_never_changes_the_file() {
    for src in ["```ps1\r\nGet-Date\r\n```\r\n", "```\ngit status\n```", "```toml\na = 1\n```\n"] {
        let mut e = Editor::load("P", src);
        let _ = view(&e);
        e.update(Msg::Expand(0, true));
        e.update(Msg::Copy(0));
        assert!(e.dirty_at.is_none());
        assert_eq!(kanban_core::markdown::serialize(&e.page), src);
    }
}

#[test]
fn choosing_code_again_keeps_language_and_file_name() {
    let src = "```powershell title=\"a.ps1\"\nGet-Date\n```\n";
    let mut e = Editor::load("P", src);
    e.update(Msg::SetKind(0, Kind::Code { lang: String::new(), file: None }));
    assert_eq!(kanban_core::markdown::serialize(&e.page), src);
}

#[test]
fn picking_a_language_saves_its_tag() {
    let mut e = Editor::load("P", "```\ngit status\n```\n");
    e.update(Msg::SetLang(0, crate::code::Lang::Plain));
    assert_eq!(kanban_core::markdown::serialize(&e.page), "```text\ngit status\n```\n");
    assert!(e.dirty_at.is_some());
}
```

- [ ] **Step 2: Run** `cargo test -p kanban docs::editor` — Expected: fails to compile (`Expand`, `SetLang`, `Copy`, `collapsed`).
- [ ] **Step 3: Implement.**
  - `Edit` (when it's an edit), `enter_block` and `set_text` set `expanded[i] = true`.
  - A collapsed block draws `code::read_only(.., FOLD)` and a "Show all N lines" button. An open one draws the numbers column beside `text_editor(..).width(max(code::width(text), available)).wrapping(Wrapping::None).highlight_with::<CodeHl>(lang, code::format)` in a horizontal scrollable; over `FOLD` lines it also has "Show less". `.id()` comes before `.highlight_with`.
  - Number lines with one `text` of `"1\n2\n…"` at the editor's size and line height, right-aligned, muted.
  - The header's `pick_list` shows `lang_for(tag, text)`. An unknown tag (`toml`) shows as the pick list's placeholder, with nothing selected.
  - `Msg::Copy(i)` does nothing in `Editor::update`; `docs_msg` returns `iced::clipboard::write(text)` for it, as `connect.rs` does.
  - After undo, the refocused block is expanded.
  - `set_kind` from Code to Code keeps the language and file name, as it already does for callout titles. Today, picking "Code" again in the Style list wipes both.
- [ ] **Step 4: Run** `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` — Expected: all pass, no warnings.
- [ ] **Step 5: Commit** — `feat(app): coloured, numbered, collapsible snippets in docs`

---

### Task 4: Paste and whole files into pages

**Files:**
- Modify: `crates/kanban/src/code.rs` (`read_file`), `crates/kanban/src/app/docs/editor.rs` (paste), `crates/kanban/src/app/docs/mod.rs` (file messages), `crates/kanban/src/app/docs/toolbar.rs` (+ Insert entry), `crates/kanban/src/app/mod.rs` (drop subscription)

**Interfaces:**
- Consumes: `detect`, `Lang::from_tag`, `Editor::insert_block`, `set_kind`, `set_text`.
- Produces:
  - `code::read_file(path: &Path) -> Result<String, String>`: UTF-8 with or without a byte-order mark, and UTF-16 LE or BE with one; line endings become `\n` and one final line break is dropped. Errors are user-facing: `“x.png” isn't a text file` (a NUL after decoding, or invalid text) and `“x.log” is too big for a page (over 200 KB)`. The size is checked before reading. `const MAX_FILE: u64 = 200 * 1024` carries a `shortcut:` comment: every autosave logs the page's whole text for undo, so bigger pages need a smaller undo record first.
  - `Editor::insert_code(&mut self, text: String, lang: String, file: Option<String>) -> Option<usize>`: turns the focused block into the snippet if it's an empty Text block, otherwise inserts after the focused block, or at the end with no focus. Inserting takes over the previous block's `gap`, exactly as `Msg::Insert` does; without that the new block joins the paragraph above it on disk. Returns the block to focus.
  - `docs::Msg::PickFile`, `docs::Msg::FilePicked(String, Option<PathBuf>)` (the page title it was asked for), `docs::Msg::Dropped(PathBuf)`.

A file's language is its extension's `from_tag`, or `detect` for an unknown extension. The tag is saved.

- [ ] **Step 1: Write the failing tests**

```rust
// code.rs
#[test]
fn reads_utf8_and_utf16_and_refuses_binary() {
    let d = tempfile::tempdir().unwrap();
    let file = |name: &str, bytes: &[u8]| { let p = d.path().join(name); std::fs::write(&p, bytes).unwrap(); p };
    let le: Vec<u8> = [0xFF, 0xFE].into_iter().chain("Write-Host 'é'\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let be: Vec<u8> = [0xFE, 0xFF].into_iter().chain("a\nb".encode_utf16().flat_map(u16::to_be_bytes)).collect();
    assert_eq!(read_file(&file("a.ps1", &le)).unwrap(), "Write-Host 'é'");
    assert_eq!(read_file(&file("b.txt", &be)).unwrap(), "a\nb");
    assert_eq!(read_file(&file("c.sh", b"\xEF\xBB\xBFls\r\n\r\n")).unwrap(), "ls\n");
    assert!(read_file(&file("d.png", b"\x89PNG\r\n\x1a\n\0\0")).unwrap_err().contains("isn't a text file"));
    assert!(read_file(&file("e.log", &vec![b'x'; 201 * 1024])).unwrap_err().contains("too big"));
    assert!(read_file(&d.path().join("missing.txt")).is_err());
}

// editor.rs
#[test]
fn pasting_lines_makes_a_snippet() {
    let paste = |s: &str| Action::Edit(Edit::Paste(std::sync::Arc::new(s.to_string())));
    let mut e = Editor::load("P", "");
    assert_eq!(e.update(Msg::Edit(0, paste("Get-Date\r\nGet-Item x\r\n"))), Some(0));
    assert_eq!(e.page.blocks[0].kind, Kind::Code { lang: "powershell".into(), file: None });
    assert_eq!(e.page.blocks[0].text, "Get-Date\nGet-Item x");
    // Beside existing text it goes after the block, which stays as it was.
    let mut e = Editor::load("P", "- item\n");
    assert_eq!(e.update(Msg::Edit(0, paste("a\nb"))), Some(1));
    assert_eq!((e.page.blocks[0].text.as_str(), e.page.blocks[1].text.as_str()), ("item", "a\nb"));
    // One line, or a line copied with its line break, is ordinary text.
    let mut e = Editor::load("P", "");
    e.update(Msg::Edit(0, paste("just words\r\n")));
    assert_eq!((&e.page.blocks[0].kind, e.page.blocks[0].text.as_str()), (&Kind::Text, "just words"));
    // Inside code it's just more code.
    let mut e = Editor::load("P", "```\nx\n```\n");
    e.update(Msg::Edit(0, paste("a\nb")));
    assert_eq!(e.page.blocks.len(), 1);
}

// docs/mod.rs
#[test]
fn dropped_file_becomes_a_named_code_block() {
    let (d, mut app) = test_app();
    write(&mut app, "A", "intro\n");
    let ps = d.path().join("install.ps1");
    std::fs::write(&ps, "Get-Date\r\n").unwrap();
    // No page open: say so, change nothing.
    let _ = app.update(Message::Docs(Msg::Dropped(ps.clone())));
    assert!(app.toasts.items.last().unwrap().text.contains("Open a page"));
    let _ = app.update(Message::Tab(BoardTab::Docs));
    let _ = app.update(Message::Docs(Msg::Open("A".into())));
    let _ = app.update(Message::Docs(Msg::Dropped(ps.clone())));
    let _ = app.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
    assert_eq!(file(&app, "A"), "intro\n\n```powershell title=\"install.ps1\"\nGet-Date\n```\n");
    // A picture is refused with a message.
    let png = d.path().join("x.png");
    std::fs::write(&png, b"\x89PNG\0").unwrap();
    let _ = app.update(Message::Docs(Msg::Dropped(png)));
    assert!(app.toasts.items.last().unwrap().text.contains("isn't a text file"));
    // The page changed while the file dialog was open: don't put it on the wrong page.
    let _ = app.update(Message::Docs(Msg::FilePicked("B".into(), Some(ps))));
    assert_eq!(app.docs.open.as_ref().unwrap().page.blocks.len(), 2);
}
```

- [ ] **Step 2: Run** `cargo test -p kanban` — Expected: fails to compile.
- [ ] **Step 3: Implement.**
  - In the `Edit` arm, before `perform`: for a `Paste` into Text, Heading, Subheading or Bullet, normalise line endings and drop the trailing line breaks. If a line break is left, call `insert_code`; if not, perform the paste with the trimmed text. Callout bodies and code keep the normal paste.
  - `choices()` also feeds the style list and `/` menu, so "Code file…" goes only into the + Insert list, where it sends `docs::Msg::PickFile`. Use `rfd::AsyncFileDialog` the way `app/mod.rs:890` does, with no filter.
  - Map `window::Event::FileDropped(p)` to `Message::Docs(Dropped(p))` in the first `listen_with`. With a modal open, the board tab showing, or no page open, toast "Open a page in Docs to add this file".
- [ ] **Step 4: Run** the workspace suite and clippy — Expected: all pass, no warnings.
- [ ] **Step 5: Commit** — `feat(app): paste and drop whole scripts into pages`

---

### Task 5: Snippets in comments

**Files:**
- Modify: `crates/kanban/src/app/card_editor.rs` (state, composer, comment view, tests), `crates/kanban/src/app/mod.rs` (`card_msg` arms, copy task)

**Interfaces:**
- Consumes: `markdown::{parse, render, fence_open}`, `code::{detect, lang_for, header, read_only, line_count, FOLD}`.
- Produces:
  - `State.new_comment: text_editor::Content`; `State.open_code: HashSet<(String, usize)>` (comment id, part index).
  - `pub enum Part { Prose(String), Code { lang: String, file: Option<String>, text: String } }` and `pub fn parts(comment: &str) -> Vec<Part>`: `Kind::Code` blocks become `Code`; every other block's `source` and `gap` are joined into `Prose` exactly as written, trimmed of outer line breaks; empty prose is dropped.
  - `Msg::NewComment(text_editor::Action)`, `Msg::CommentEnter`, `Msg::CommentFence`, `Msg::CopyCode(String)`, `Msg::ShowCode(String, usize)`.

`card_msg` returns nothing today. Make it return `Task<Message>` so `CopyCode` can write to the clipboard.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn comments_split_into_prose_and_code() {
    let c = "Try *this*:\n```powershell\nGet-Date\n```\nthen `run` it";
    assert_eq!(parts(c), vec![Part::Prose("Try *this*:".into()), Part::Code { lang: "powershell".into(), file: None, text: "Get-Date".into() }, Part::Prose("then `run` it".into())]);
    assert_eq!(parts("a\n\n- b\n| c |"), vec![Part::Prose("a\n\n- b\n| c |".into())], "prose is shown exactly as written");
    assert_eq!(parts("```\nnever closed"), vec![Part::Prose("```\nnever closed".into())]);
}

#[test]
fn enter_posts_except_inside_an_open_fence() {
    let (_d, mut app) = test_app();
    let id = add_card(&mut app, 0, "a");
    app.open_card(id.clone());
    type_comment(&mut app, "```"); // a test helper: one Insert per character
    let _ = app.update(Message::Card(Msg::CommentEnter));
    assert!(app.card(&id).unwrap().comments.is_empty(), "the fence is still open");
    type_comment(&mut app, "ls");
    let _ = app.update(Message::Card(Msg::CommentEnter));
    type_comment(&mut app, "```");
    let _ = app.update(Message::Card(Msg::CommentEnter));
    assert_eq!(app.card(&id).unwrap().comments[0].text, "```\nls\n```");
    assert_eq!(editor(&app).new_comment.text().trim(), "");
}

#[test]
fn pasted_code_with_fences_stays_one_snippet() {
    let (_d, mut app) = test_app();
    let id = add_card(&mut app, 0, "a");
    app.open_card(id.clone());
    type_comment(&mut app, "see ");
    paste_comment(&mut app, "# Readme\r\n```\r\nls\r\n```\r\n");
    let _ = app.update(Message::Card(Msg::PostComment));
    let posted = parts(&app.card(&id).unwrap().comments[0].text);
    assert_eq!(posted.len(), 2);
    assert_eq!(posted[0], Part::Prose("see".into()));
    assert!(matches!(&posted[1], Part::Code { text, .. } if text == "# Readme\n```\nls\n```"));
}

#[test]
fn code_button_wraps_the_selection() {
    let (_d, mut app) = test_app();
    let id = add_card(&mut app, 0, "a");
    app.open_card(id);
    type_comment(&mut app, "git status");
    let _ = app.update(Message::Card(Msg::NewComment(Action::SelectAll)));
    let _ = app.update(Message::Card(Msg::CommentFence));
    assert_eq!(parts(&editor(&app).new_comment.text()), vec![Part::Code { lang: "git".into(), file: None, text: "git status".into() }]);
}
```

Update `post_comment_is_immediate_and_undoable` to the new `NewComment` message.

- [ ] **Step 2: Run** `cargo test -p kanban card_editor` — Expected: fails to compile.
- [ ] **Step 3: Implement.**
  - The composer is a `text_editor` (min height one line, max height 160 px) with `</>` and Post beside it. Its `key_binding` returns `None` unless focused; plain Enter sends `CommentEnter`, and Shift+Enter is `Binding::Enter`.
  - `CommentEnter` adds a line when `fence_open` is true for the text up to the caret; otherwise it posts.
  - A multi-line paste outside an open fence pastes `render(&Kind::Code{lang: detect(..).tag(), ..}, text, &[])` on its own lines. Inside an open fence, or for one line, it pastes normally.
  - `CommentFence` does the same with the selection. With nothing selected it inserts an empty fence and puts the caret inside.
  - Prose draws as text with `` `x` `` pairs in MONO orange through `rich_text`. Code draws with `code::header` and `code::read_only`, with "Show all N lines" / "Show less" over `FOLD`.
- [ ] **Step 4: Run** the workspace suite and clippy — Expected: all pass, no warnings.
- [ ] **Step 5: Commit** — `feat(app): code snippets in comments`
- [ ] **Step 6: Hands-on check** on a scratch `KANBAN_DATA_DIR`:
  - Open a page with one fence per language, and one 60-line script with a 300-character line. Check the colours, that each line number sits level with its line at Small, Normal and Large text, and that sideways scrolling works.
  - Click in the middle of a long line after scrolling: the caret lands where clicked.
  - Paste a real multi-line script; Insert → Code file; drop a `.ps1` and a `.png` from Explorer.
  - Change a language; Copy, and compare the clipboard with the source.
  - In a comment: paste a script, type a fence by hand, use `</>`, Enter and Shift+Enter, then collapse and expand.
  - Close, reopen, and compare the untouched blocks' bytes.

## Left out (with reasons)

- Pictures, video, audio, YouTube and the Files list are stage 6c.
- Snippets in card descriptions: the spec only puts them in docs and comments.
- Claude's tools need no change: `add_comment` and `write_doc` already store fenced code as written.
