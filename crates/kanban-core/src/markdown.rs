//! Doc pages as blocks. Anything the editor doesn't model is kept as an opaque Markdown block,
//! and untouched blocks are written back byte for byte.


use std::cmp::Reverse;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub blocks: Vec<Block>,
    pub crlf: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub kind: Kind,
    /// The visible text, without Markdown markers. For `Markdown` blocks, the raw source.
    pub text: String,
    pub spans: Vec<Span>,
    /// The block's exact original bytes, without the line break after it. `None` = new or edited.
    pub source: Option<String>,
    /// The line break and blank lines after the block, kept as they were. Empty = the default.
    pub gap: String,
}

impl Block {
    pub fn new(kind: Kind, text: impl Into<String>) -> Block {
        Block { kind, text: text.into(), spans: Vec::new(), source: None, gap: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Text,
    Heading,
    Subheading,
    Bullet,
    Callout { kind: CalloutKind, title: String },
    Code { lang: String, file: Option<String> },
    Divider,
    /// `![[file]]`: a picture, video or audio file of this board. The text is what's inside the brackets.
    Embed,
    /// A YouTube link on its own line. The text is the link.
    YouTube,
    Markdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
    Audio,
}

/// What `media_kind` accepts, for file dialogs.
pub const MEDIA_EXTENSIONS: [&str; 17] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "mp4", "m4v", "mov", "webm", "mkv", "avi", "wmv", "wav", "mp3", "ogg", "flac"];

/// What a file is, by its extension.
pub fn media_kind(file: &str) -> Option<MediaKind> {
    Some(match file.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => MediaKind::Image,
        "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "wmv" => MediaKind::Video,
        "wav" | "mp3" | "ogg" | "flac" => MediaKind::Audio,
        _ => return None,
    })
}

/// The file an embed shows, without a `|300` size. Only plain media file names: a page must never
/// reach a file outside its board.
pub fn embed_file(text: &str) -> Option<&str> {
    let name = text.split('|').next()?;
    let plain = !name.starts_with('.') && !name.contains(['[', ']', '#', '^']) && crate::ops::docs::sanitize_title(name) == name;
    (plain && media_kind(name).is_some()).then_some(name)
}

/// The video ID in a YouTube link.
pub fn youtube_id(url: &str) -> Option<&str> {
    if url.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"') {
        return None;
    }
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/')?;
    let start = match host {
        "youtu.be" => path,
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" => match path.strip_prefix("watch?") {
            Some(query) => query.split(['&', '#']).find_map(|p| p.strip_prefix("v="))?,
            None => ["shorts/", "live/", "embed/"].iter().find_map(|p| path.strip_prefix(p))?,
        },
        _ => return None,
    };
    let id = start.split(['?', '&', '#', '/']).next()?;
    (id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then_some(id)
}

/// The block a single line is, if it's an embed or a YouTube link.
fn media_line(line: &str) -> Option<(Kind, &str)> {
    if youtube_id(line).is_some() {
        return Some((Kind::YouTube, line));
    }
    let inner = line.strip_prefix("![[")?.strip_suffix("]]")?;
    embed_file(inner).map(|_| (Kind::Embed, inner))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalloutKind {
    Warning,
    Tip,
    Note,
    Danger,
}

impl CalloutKind {
    pub const ALL: [CalloutKind; 4] = [CalloutKind::Warning, CalloutKind::Tip, CalloutKind::Note, CalloutKind::Danger];

    pub fn name(self) -> &'static str {
        match self {
            CalloutKind::Warning => "warning",
            CalloutKind::Tip => "tip",
            CalloutKind::Note => "note",
            CalloutKind::Danger => "danger",
        }
    }
}

/// A style over `range`, in bytes of the block's text (always on char boundaries).
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub range: Range<usize>,
    pub style: Style,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Style {
    Bold,
    Italic,
    Code,
    Link(String),
    /// `[[Page]]` or `[[Page|label]]`: the page it names.
    Page(String),
}

/// What a link to a card points at: `card:` and its id.
pub const CARD: &str = "card:";

/// `s` as the text of a link, without the signs that can't be in one.
pub fn link_label(s: &str) -> String {
    let fits = |s: &str| {
        let span = Span { range: 0..s.len(), style: Style::Link("x".into()) };
        inline_parse(&inline_render(s, std::slice::from_ref(&span))).is_some_and(|(t, v)| t == s && v == [span])
    };
    let s = s.replace('[', "(").replace(']', ")").replace(['\n', '\r'], " ");
    if fits(&s) { s } else { s.replace(['*', '`', '\\', '<', '&', '_', '~', '!'], " ").trim().to_string() }
}

/// The web addresses written out in `text`, without the full stop or bracket that follows them.
pub fn web_addresses(text: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (i, _) in text.match_indices("http") {
        if out.last().is_some_and(|r| i < r.end) || text[..i].ends_with(char::is_alphanumeric) {
            continue;
        }
        let rest = &text[i..];
        let mut s = &rest[..rest.find(|c: char| c.is_whitespace() || "\"<>`".contains(c)).unwrap_or(rest.len())];
        while let Some(c) = s.chars().last()
            && (".,;:!?'*]".contains(c) || c == ')' && s.matches(')').count() > s.matches('(').count())
        {
            s = &s[..s.len() - c.len_utf8()];
        }
        if crate::model::is_web(s) {
            out.push(i..i + s.len());
        }
    }
    out
}

/// The page and label of the `[[Page]]` that `rest` starts with, and how long it is.
fn page_link(rest: &str) -> Option<(&str, &str, usize)> {
    let inner = rest.strip_prefix("[[")?;
    // No link is this long, so a text full of open brackets isn't read to its end for each.
    let inner = &inner[..inner.floor_char_boundary(2000)];
    let mut n = inner.find("]]")?;
    // A title may end in a bracket.
    n += inner[n + 2..].chars().take_while(|c| *c == ']').count();
    let inner = &inner[..n];
    let (page, label) = inner.split_once('|').unwrap_or((inner, inner));
    (!page.trim().is_empty() && !label.trim().is_empty() && !inner.contains('\n')).then_some((page, label, n + 4))
}

/// `md` with its page links blanked out, as their titles may hold signs that mean something elsewhere.
fn without_pages(md: &str) -> String {
    let (mut out, mut i) = (String::new(), 0);
    while let Some(c) = md[i..].chars().next() {
        if c == '[' && !md[..i].ends_with(['\\', '!']) && let Some((.., n)) = page_link(&md[i..]) {
            out.push_str(&"x".repeat(n));
            i += n;
        } else {
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

fn blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// The fence character and length if `line` opens a fenced code block.
fn fence_of(line: &str) -> Option<(char, usize)> {
    let c = line.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = line.chars().take_while(|x| *x == c).count();
    (n >= 3).then_some((c, n))
}

fn closes(line: &str, (c, n): (char, usize)) -> bool {
    let t = line.trim_end();
    t.len() >= n && t.chars().all(|x| x == c)
}

/// Whether `text` ends inside a fenced code block that isn't closed yet.
pub fn fence_open(text: &str) -> bool {
    open_fence(text).is_some()
}

/// The line that closes the fence still open at the end of `text`.
pub(crate) fn closing(text: &str) -> Option<String> {
    open_fence(text).map(|(_, (c, n))| c.to_string().repeat(n))
}

/// Where the fence still open at the end of `text` starts, with its character and length.
fn open_fence(text: &str) -> Option<(usize, (char, usize))> {
    let mut open = None;
    let mut at = 0;
    for line in text.split('\n') {
        open = match open {
            Some((_, f)) if closes(line, f) => None,
            None => fence_of(line).map(|f| (at, f)),
            still => still,
        };
        at += line.len() + 1;
    }
    open
}

/// The shortest backtick fence that `code` can't close: longer than any inside it.
fn fence_for(code: &str) -> usize {
    code.lines().filter_map(|l| fence_of(l.trim_start())).filter(|f| f.0 == '`').map(|f| f.1 + 1).max().unwrap_or(3)
}

/// Puts `code` in place of `range`, which starts inside an open fence, and makes that fence longer
/// where `code` would close it. Returns the new text and the offset after `code`.
pub fn paste_into_fence(text: &str, range: Range<usize>, code: &str) -> (String, usize) {
    let (mut head, mut tail) = (text[..range.start].to_string(), text[range.end..].to_string());
    if let Some((at, (c, n))) = open_fence(&head).filter(|(_, (c, n))| *c == '`' && fence_for(code) > *n) {
        let more = "`".repeat(fence_for(code) - n);
        head.insert_str(at, &more);
        // The line the caret is on isn't a closing fence; look from the next one.
        let mut pos = 0;
        for line in text[range.end..].split('\n') {
            if pos > 0 && closes(line, (c, n)) {
                tail.insert_str(pos, &more);
                break;
            }
            pos += line.len() + 1;
        }
    }
    let end = head.len() + code.len();
    (head + code + &tail, end)
}

pub fn parse(src: &str) -> Page {
    let crlf = src.contains("\r\n");
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let mut blocks = Vec::new();
    let mut i = lines.iter().position(|l| !blank(l)).unwrap_or(lines.len());
    if i > 0 {
        // Leading blank lines ride on an empty block so they survive.
        blocks.push(Block { kind: Kind::Markdown, text: String::new(), spans: Vec::new(), source: Some(String::new()), gap: lines[..i].concat() });
    }
    let media = |l: &str| media_line(l.trim_end_matches(['\r', '\n'])).is_some();
    while i < lines.len() {
        let start = i;
        if let Some(fence) = fence_of(lines[i]) {
            i += 1;
            while i < lines.len() && !closes(lines[i], fence) {
                i += 1;
            }
            i = (i + 1).min(lines.len());
        } else if media(lines[i]) {
            i += 1;
        } else {
            i += 1;
            while i < lines.len() && !blank(lines[i]) && !lines[i].starts_with("- ") && fence_of(lines[i]).is_none() && !media(lines[i]) {
                i += 1;
            }
        }
        let end = i;
        while i < lines.len() && blank(lines[i]) {
            i += 1;
        }
        let chunk = lines[start..end].concat();
        let content = chunk.strip_suffix('\n').map(|c| c.strip_suffix('\r').unwrap_or(c)).unwrap_or(&chunk);
        let gap = chunk[content.len()..].to_string() + &lines[end..i].concat();
        blocks.push(classify(content, crlf, gap));
    }
    Page { blocks, crlf }
}

/// Models the chunk only if writing the model back reproduces it exactly; otherwise it's opaque.
fn classify(content: &str, crlf: bool, gap: String) -> Block {
    let norm = content.replace("\r\n", "\n");
    let endings_ok = if crlf { norm.replace('\n', "\r\n") == content } else { !content.contains('\r') };
    match endings_ok.then(|| model(&norm)).flatten() {
        Some((kind, text, spans)) if render(&kind, &text, &spans) == norm => {
            Block { kind, text, spans, source: Some(content.into()), gap }
        }
        _ => Block { kind: Kind::Markdown, text: content.into(), spans: Vec::new(), source: Some(content.into()), gap },
    }
}

fn model(norm: &str) -> Option<(Kind, String, Vec<Span>)> {
    let lines: Vec<&str> = norm.split('\n').collect();
    let one = lines.len() == 1;
    let first = lines[0];
    if let Some((c, n)) = fence_of(first) {
        let info = (c == '`' && lines.len() >= 2).then(|| &first[n..])?;
        let (lang, file) = match info.split_once(' ') {
            None => (info.to_string(), None),
            Some((lang, rest)) => {
                let f = rest.strip_prefix("title=\"")?.strip_suffix('"').filter(|f| !f.contains('"'))?;
                (lang.to_string(), Some(f.to_string()))
            }
        };
        return Some((Kind::Code { lang, file }, lines[1..lines.len() - 1].join("\n"), Vec::new()));
    }
    if one && norm == "---" {
        return Some((Kind::Divider, String::new(), Vec::new()));
    }
    let styled = |kind: Kind, md: &str| inline_parse(md).map(|(t, s)| (kind, t, s));
    if one && let Some(rest) = norm.strip_prefix("## ") {
        return styled(Kind::Subheading, rest);
    }
    if one && let Some(rest) = norm.strip_prefix("# ") {
        return styled(Kind::Heading, rest);
    }
    if one && let Some(rest) = norm.strip_prefix("- ") {
        return styled(Kind::Bullet, rest);
    }
    if let Some(rest) = first.strip_prefix("> [!") {
        let (name, title) = rest.split_once(']')?;
        let kind = *CalloutKind::ALL.iter().find(|k| k.name() == name)?;
        let title = if title.is_empty() { "" } else { title.strip_prefix(' ')? };
        let body: Option<Vec<&str>> = lines[1..].iter().map(|l| if *l == ">" { Some("") } else { l.strip_prefix("> ") }).collect();
        return styled(Kind::Callout { kind, title: title.into() }, &body?.join("\n"));
    }
    if let Some((kind, text)) = media_line(norm) {
        return Some((kind, text.into(), Vec::new()));
    }
    if !lines.iter().all(|l| plain_line(l)) {
        return None;
    }
    styled(Kind::Text, norm)
}

/// False for a line that Markdown would read as something other than paragraph text.
fn plain_line(l: &str) -> bool {
    if l.starts_with("    ") || l.starts_with('\t') {
        return false;
    }
    let t = l.trim_start();
    let starts = ["#", ">", "- ", "* ", "+ ", "|", "```", "~~~", "[^"];
    if starts.iter().any(|p| t.starts_with(p)) || t == "-" || t == "*" || t == "+" {
        return false;
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") ") || &t[digits..] == "." || &t[digits..] == ")") {
        return false;
    }
    // Setext underlines and thematic breaks.
    let marks: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    marks.is_empty() || !marks.chars().all(|c| "-=*_".contains(c))
}

/// Visible text and spans for the inline Markdown the editor models, or `None` for anything else.
pub fn inline_parse(md: &str) -> Option<(String, Vec<Span>)> {
    let plain = without_pages(md);
    if ["~~", "__", "![", "[^", "``"].iter().any(|b| plain.contains(b)) {
        return None;
    }
    let b = plain.as_bytes();
    let mut escaped = false;
    for (i, &c) in b.iter().enumerate() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        let next = b.get(i + 1).copied().unwrap_or(b' ');
        let bad = match c {
            b'\\' => {
                escaped = next.is_ascii_punctuation();
                false
            }
            // Underscores only inside words (snake_case); `_x_` is emphasis.
            b'_' => !(i > 0 && b[i - 1].is_ascii_alphanumeric() && next.is_ascii_alphanumeric()),
            b'<' => next.is_ascii_alphabetic() || b"/!?".contains(&next),
            b'&' => {
                let n = b[i + 1..].iter().take_while(|x| x.is_ascii_alphanumeric() || **x == b'#').count();
                n > 0 && b.get(i + 1 + n) == Some(&b';')
            }
            _ => false,
        };
        if bad {
            return None;
        }
    }
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut open: [Option<usize>; 2] = [None, None];
    let mut i = 0;
    while i < md.len() {
        let rest = &md[i..];
        let c = rest.chars().next()?;
        match c {
            // A backslash before punctuation makes it plain text; before anything else it's literal.
            '\\' if rest[1..].starts_with(|n: char| n.is_ascii_punctuation()) => {
                text.push_str(&rest[1..2]);
                i += 2;
            }
            '`' => {
                let j = rest[1..].find('`').filter(|j| *j > 0)?;
                let s = text.len();
                text.push_str(&rest[1..1 + j]);
                spans.push(Span { range: s..text.len(), style: Style::Code });
                i += j + 2;
            }
            '[' if let Some((page, label, n)) = page_link(rest) => {
                let s = text.len();
                text.push_str(label);
                spans.push(Span { range: s..text.len(), style: Style::Page(page.into()) });
                i += n;
            }
            '[' => {
                let k = rest.find("](")?;
                let label = &rest[1..k];
                let m = rest[k + 2..].find(')')?;
                let url = &rest[k + 2..k + 2 + m];
                if label.is_empty() || label.contains(['[', ']', '*', '`']) || url.is_empty() || url.contains(char::is_whitespace) || url.contains('(') {
                    return None;
                }
                let s = text.len();
                text.push_str(label);
                spans.push(Span { range: s..text.len(), style: Style::Link(url.into()) });
                i += k + 3 + m;
            }
            ']' => return None,
            '*' => {
                let n = rest.chars().take_while(|x| *x == '*').count();
                let prev_ws = md[..i].chars().last().is_none_or(char::is_whitespace);
                let next_ws = rest[n..].chars().next().is_none_or(char::is_whitespace);
                // Indexes into `open`: 0 = bold, 1 = italic, opened outer-first and closed inner-first.
                let which: &[usize] = match n {
                    1 => &[1],
                    2 => &[0],
                    3 => &[0, 1],
                    _ => return None,
                };
                if which.iter().all(|w| open[*w].is_some()) && !prev_ws {
                    for w in which.iter().rev() {
                        let s = open[*w].take()?;
                        spans.push(Span { range: s..text.len(), style: if *w == 0 { Style::Bold } else { Style::Italic } });
                    }
                } else if which.iter().all(|w| open[*w].is_none()) && !next_ws {
                    for w in which {
                        open[*w] = Some(text.len());
                    }
                } else if prev_ws && next_ws {
                    text.push_str(&rest[..n]);
                } else {
                    return None;
                }
                i += n;
            }
            _ => {
                text.push(c);
                i += c.len_utf8();
            }
        }
    }
    // No one styles that much in one paragraph, and writing it out takes time with the square of it.
    if open.iter().any(Option::is_some) || spans.len() > 1000 {
        return None;
    }
    spans.sort_by_key(|s| (s.range.start, Reverse(s.range.end)));
    Some((text, spans))
}

/// `md` with backslashes before the signs that `inline_parse` gives up at, outside code and links, so that the rest can
/// still be shown with its styles.
pub(crate) fn loose_links(md: &str) -> String {
    let (mut out, mut i) = (String::new(), 0);
    while let Some(c) = md[i..].chars().next() {
        let rest = &md[i..];
        let whole = match c {
            '\\' => rest.chars().nth(1).map(|n| 1 + n.len_utf8()),
            '`' => rest[1..].find('`').filter(|n| *n > 0).map(|n| n + 2),
            '[' => page_link(rest).map(|p| p.2).or_else(|| {
                // No link is this long, so a text full of open brackets isn't read to its end for each.
                let near = &rest[..rest.floor_char_boundary(2000)];
                let end = near.find("](").and_then(|k| Some(k + near[k..].find(')')? + 1))?;
                inline_parse(&near[..end]).map(|_| end)
            }),
            _ => None,
        };
        if whole.is_none() && "[]<&_~^`".contains(c) {
            out.push('\\');
        }
        let n = whole.unwrap_or(c.len_utf8());
        out.push_str(&rest[..n]);
        i += n;
    }
    out
}

fn rank(s: &Style) -> u8 {
    match s {
        Style::Bold => 0,
        Style::Italic => 1,
        Style::Link(_) | Style::Page(_) => 2,
        Style::Code => 3,
    }
}

/// The Markdown for `text` with `spans`; outer spans open first and close last. Written as-is when
/// that reads back the same (so hand-written files keep their bytes), else with backslash escapes.
pub fn inline_render(text: &str, spans: &[Span]) -> String {
    let mut spans = spans.to_vec();
    // Typed into, a page link's words can become ones that no link can hold.
    spans.retain(|s| !matches!(s.style, Style::Page(_)) || !text[s.range.clone()].trim().is_empty() && !text[s.range.clone()].contains(['\n', '|']) && !text[s.range.clone()].contains("]]"));
    // Markdown has no styles within a link's words, only around the whole link.
    let links: Vec<Span> = spans.iter().filter(|s| rank(&s.style) == 2).cloned().collect();
    for l in links.iter().map(|l| &l.range) {
        spans = std::mem::take(&mut spans).into_iter().flat_map(|s| {
            let r = s.range.clone();
            let keep = rank(&s.style) == 2 || r.end <= l.start || r.start >= l.end || s.style != Style::Code && r.start <= l.start && r.end >= l.end;
            let pieces = if keep { [r, 0..0] } else { [r.start..l.start, l.end..r.end] };
            pieces.map(|range| Span { range, style: s.style.clone() })
        }).filter(|s| s.range.start < s.range.end).collect();
    }
    spans.sort_by_key(|s| (s.range.start, Reverse(s.range.end)));
    // Touching spans of one style (`**a****b**` reads as neither) become one.
    let mut merged: Vec<Span> = Vec::new();
    for s in spans {
        match merged.iter_mut().find(|m| m.style == s.style && !matches!(s.style, Style::Page(_)) && m.range.end == s.range.start) {
            Some(m) => m.range.end = s.range.end,
            None => merged.push(s),
        }
    }
    merged.sort_by_key(|s| (s.range.start, Reverse(s.range.end)));
    let raw = render_spans(text, &merged, false);
    if inline_parse(&raw).is_some_and(|(t, s)| t == text && s == merged) { raw } else { render_spans(text, &merged, true) }
}

fn render_spans(text: &str, spans: &[Span], escape: bool) -> String {
    // Code and link text are written as they are.
    let verbatim = |a: usize, b: usize| spans.iter().any(|s| matches!(s.style, Style::Code | Style::Link(_) | Style::Page(_)) && s.range.start <= a && b <= s.range.end);
    let push = |out: &mut String, a: usize, b: usize| {
        if !escape || verbatim(a, b) {
            out.push_str(&text[a..b]);
            return;
        }
        for c in text[a..b].chars() {
            if "\\*_[]<&`~".contains(c) {
                out.push('\\');
            }
            out.push(c);
        }
    };
    let mut ev: Vec<((usize, u8, usize, u8), String)> = Vec::new();
    for s in spans {
        let (open, close) = match &s.style {
            Style::Bold => ("**".into(), "**".into()),
            Style::Italic => ("*".into(), "*".into()),
            Style::Code => ("`".into(), "`".into()),
            Style::Link(url) => ("[".into(), format!("]({url})")),
            Style::Page(p) if text[s.range.clone()] == **p => ("[[".into(), "]]".into()),
            Style::Page(p) => (format!("[[{p}|"), "]]".into()),
        };
        let r = rank(&s.style);
        ev.push(((s.range.end, 0, usize::MAX - s.range.start, 3 - r), close));
        ev.push(((s.range.start, 1, usize::MAX - s.range.end, r), open));
    }
    ev.sort_by_key(|e| e.0);
    let mut out = String::new();
    let mut last = 0;
    for ((pos, ..), marker) in ev {
        push(&mut out, last, pos);
        out.push_str(&marker);
        last = pos;
    }
    push(&mut out, last, text.len());
    out
}

/// Escapes the first mark of a paragraph line that Markdown would read as something else
/// (`# `, `- `, `1. `, `>`, `|`, `---`…).
fn escape_line_starts(md: String) -> String {
    let lines: Vec<String> = md
        .split('\n')
        .map(|l| {
            if plain_line(l) {
                return l.to_string();
            }
            let p = l.len() - l.trim_start().len();
            let digits = l[p..].chars().take_while(char::is_ascii_digit).count();
            let at = p + digits;
            match l[at..].chars().next() {
                Some(c) if c.is_ascii_punctuation() => format!("{}\\{}", &l[..at], &l[at..]),
                _ => l.to_string(),
            }
        })
        .collect();
    lines.join("\n")
}

/// A block's Markdown, with `\n` line breaks.
pub fn render(kind: &Kind, text: &str, spans: &[Span]) -> String {
    let inline = || inline_render(text, spans);
    match kind {
        Kind::Text => escape_line_starts(inline()),
        Kind::Heading => format!("# {}", inline()),
        Kind::Subheading => format!("## {}", inline()),
        Kind::Bullet => format!("- {}", inline()),
        Kind::Callout { kind, title } => {
            let mut out = format!("> [!{}]", kind.name());
            if !title.is_empty() {
                out += &format!(" {title}");
            }
            if !text.is_empty() {
                for line in inline().split('\n') {
                    out += if line.is_empty() { "\n>".to_string() } else { format!("\n> {line}") }.as_str();
                }
            }
            out
        }
        Kind::Code { lang, file } => {
            let title = file.as_ref().map(|f| format!(" title=\"{f}\"")).unwrap_or_default();
            let body = if text.is_empty() { String::new() } else { format!("{text}\n") };
            // Longer than any fence inside, so the code can't close its own block.
            let fence = "`".repeat(fence_for(text));
            format!("{fence}{lang}{title}\n{body}{fence}")
        }
        Kind::Divider => "---".into(),
        Kind::Embed => format!("![[{text}]]"),
        // A link still being typed isn't written.
        Kind::YouTube => if youtube_id(text).is_some() { text.into() } else { String::new() },
        Kind::Markdown => text.into(),
    }
}

/// Untouched blocks are written as they were; edited and new ones are rendered.
pub fn serialize(page: &Page) -> String {
    pieces(page).into_iter().flat_map(|(b, gap)| [b, gap]).collect()
}

/// Each block as it's written, and what comes after it.
pub fn pieces(page: &Page) -> Vec<(String, String)> {
    let eol = if page.crlf { "\r\n" } else { "\n" };
    let piece = |(i, b): (usize, &Block)| {
        let block = b.source.clone().unwrap_or_else(|| render(&b.kind, &b.text, &b.spans).replace('\n', eol));
        let gap = match page.blocks.get(i + 1) {
            _ if !b.gap.is_empty() => b.gap.clone(),
            Some(next) if b.kind == Kind::Bullet && next.kind == Kind::Bullet => eol.into(),
            Some(_) => eol.repeat(2),
            None if b.source.is_none() => eol.into(),
            None => String::new(),
        };
        (block, gap)
    };
    page.blocks.iter().enumerate().map(piece).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Finding: ordinary typed text must come back as an editable paragraph, not a kept-as-written box.
    #[test]
    fn typed_punctuation_stays_editable() {
        let texts = [
            "C:\\Temp", "array[0]", "see [1]", "x<y", "x <b> y", "snake_case_", "&amp;", "1. Step one", "2) two",
            "# not a heading", "- not a bullet", "> not a quote", "| not a table", "---", "===", "a * b",
            "~~not struck~~", "`tick", "back\\*slash", "*not italic*", "two\n# lines",
        ];
        for t in texts {
            let md = render(&Kind::Text, t, &[]);
            let page = parse(&md);
            assert_eq!(page.blocks.len(), 1, "{t:?} -> {md:?}");
            assert_eq!((&page.blocks[0].kind, page.blocks[0].text.as_str()), (&Kind::Text, t), "{t:?} -> {md:?}");
            assert!(page.blocks[0].spans.is_empty(), "{t:?} -> {md:?}");
        }
        // Deleting the space between two bold words leaves touching spans.
        let touching = [Span { range: 0..1, style: Style::Bold }, Span { range: 1..2, style: Style::Bold }];
        let page = parse(&render(&Kind::Text, "ab", &touching));
        assert_eq!(page.blocks[0].kind, Kind::Text);
        assert_eq!(page.blocks[0].spans, vec![Span { range: 0..2, style: Style::Bold }]);
        // A hand-written line that already parsed keeps its exact bytes.
        for src in ["a * b and snake_case", "C:\\Temp is fine", "x < y & z"] {
            assert_eq!(serialize(&parse(src)), src);
            assert_eq!(parse(src).blocks[0].kind, Kind::Text, "{src}");
        }
    }

    const CORPUS: &str = "---\r\ntitle: Guide\r\n---\r\n\r\n# Getting started\r\n\r\nSome **bold** and *italic* with `code` and [a link](https://x.y).  \r\nSecond line\tof para.\r\n\r\n| a | b |\r\n|---|---|\r\n| 1 | 2 |\r\n\r\n<div>html</div>\r\n\r\nA footnote[^1].\r\n\r\n[^1]: The note.\r\n\r\n- one\r\n  - two\r\n    - three\r\n- four\r\n\r\n![[pic.png]]\r\nhttps://youtu.be/aqz-KE-bpKQ\r\n\r\n> [!warning] Careful\r\n> Body *text*\r\n\r\n```powershell title=\"install.ps1\"\r\nwrite-host hi\r\n```\r\n\r\n\r\n\r\nNo final newline";
    const PARA: &str = "Some **bold** and *italic* with `code` and [a link](https://x.y).  \r\nSecond line\tof para.";

    #[test]
    fn untouched_page_is_byte_identical() {
        assert_eq!(serialize(&parse(CORPUS)), CORPUS);
        for s in ["", "\n\n", "  \nx", "x\n", "```\nunclosed", "a\rb\n", "- a\n- b"] {
            assert_eq!(serialize(&parse(s)), s, "{s:?}");
        }
    }

    #[test]
    fn editing_one_block_keeps_the_rest() {
        let mut p = parse(CORPUS);
        let b = p.blocks.iter_mut().find(|b| b.text.starts_with("Some")).unwrap();
        assert_eq!(b.kind, Kind::Text);
        b.text = "Changed\nhere".into();
        b.spans.clear();
        b.source = None;
        assert_eq!(serialize(&p), CORPUS.replace(PARA, "Changed\r\nhere"));
    }

    #[test]
    fn kinds_parse() {
        let p = parse("# H\n\n## S\n\n- b\n\n> [!tip] T\n> body\n>\n> more\n\n```rust\nfn x() {}\n```\n\n```ps1 title=\"a.ps1\"\nx\n```\n\n---\n\nplain\n\n> [!note]\n\n> [!danger] D\n\n> [!warning] W\n");
        let kinds: Vec<Kind> = p.blocks.iter().map(|b| b.kind.clone()).collect();
        use CalloutKind::*;
        assert_eq!(
            kinds,
            vec![
                Kind::Heading,
                Kind::Subheading,
                Kind::Bullet,
                Kind::Callout { kind: Tip, title: "T".into() },
                Kind::Code { lang: "rust".into(), file: None },
                Kind::Code { lang: "ps1".into(), file: Some("a.ps1".into()) },
                Kind::Divider,
                Kind::Text,
                Kind::Callout { kind: Note, title: "".into() },
                Kind::Callout { kind: Danger, title: "D".into() },
                Kind::Callout { kind: Warning, title: "W".into() },
            ]
        );
        assert_eq!(p.blocks[3].text, "body\n\nmore");
        assert_eq!(p.blocks[4].text, "fn x() {}");
        assert_eq!(p.blocks[0].text, "H");
    }

    #[test]
    fn inline_round_trip() {
        for md in ["a **b** *c* `d` [e](http://x)", "é **ü** 😀 ***both*** snake_case 2 * 3 a < b"] {
            let (text, spans) = inline_parse(md).unwrap();
            assert_eq!(inline_render(&text, &spans), md);
        }
        let (text, spans) = inline_parse("a **b** *c* `d` [e](http://x)").unwrap();
        assert_eq!(text, "a b c d e");
        assert_eq!(
            spans,
            vec![
                Span { range: 2..3, style: Style::Bold },
                Span { range: 4..5, style: Style::Italic },
                Span { range: 6..7, style: Style::Code },
                Span { range: 8..9, style: Style::Link("http://x".into()) },
            ]
        );
    }

    #[test]
    fn unknown_inline_becomes_markdown_block() {
        for s in ["~~gone~~", "_x_", "a <b>tag</b>", "![[a note]]", "- [ ] task", "1. one", "  - nested", "&amp;"] {
            assert_eq!(parse(s).blocks[0].kind, Kind::Markdown, "{s:?}");
        }
        // A Markdown escape is plain text now, and keeps its bytes.
        assert_eq!((parse("x\\*").blocks[0].kind.clone(), parse("x\\*").blocks[0].text.as_str()), (Kind::Text, "x*"));
        assert_eq!(serialize(&parse("x\\*")), "x\\*");
    }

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

    #[test]
    fn page_links_round_trip() {
        let src = "See [[My_plan__v2]], **[[A & B; C|the plan]]** and [[Notes [old]]], [Card · Doing](card:ab12)";
        let (text, spans) = inline_parse(src).unwrap();
        assert_eq!(text, "See My_plan__v2, the plan and Notes [old], Card · Doing");
        let pages: Vec<_> = spans.iter().filter_map(|s| match &s.style { Style::Page(p) => Some((p.as_str(), &text[s.range.clone()])), _ => None }).collect();
        assert_eq!(pages, [("My_plan__v2", "My_plan__v2"), ("A & B; C", "the plan"), ("Notes [old]", "Notes [old]")]);
        assert_eq!(inline_render(&text, &spans), src);
        // Brackets that were only typed stay text, and a label that can't be one does too.
        let typed = inline_render("a [[b]] c", &[]);
        assert_eq!(inline_parse(&typed).unwrap(), ("a [[b]] c".into(), vec![]));
        let broken = [Span { range: 0..3, style: Style::Page("x".into()) }];
        assert_eq!(inline_parse(&inline_render("a|b", &broken)).unwrap(), ("a|b".into(), vec![]));
        let twice = [Span { range: 0..1, style: Style::Page("A".into()) }, Span { range: 1..2, style: Style::Page("A".into()) }];
        assert_eq!(inline_render("AA", &twice), "[[A]][[A]]");
        // Styles that cut through a link stop at it.
        let cut = [Span { range: 0..3, style: Style::Bold }, Span { range: 2..5, style: Style::Link("u".into()) }];
        assert_eq!(inline_render("abcde", &cut), "**ab**[cde](u)");
        for odd in ["[[]]", "[[ ]]", "[[a|]]", "[[a", "[[a\nb]]"] {
            assert!(inline_parse(odd).is_none_or(|(_, s)| s.is_empty()), "{odd}");
        }
    }

    #[test]
    fn any_title_fits_in_a_link() {
        for t in ["Fix [bug] *now*", "a `b` c", "<b>bold</b> &amp; more", "snake_case _x_", "\\ ~~no~~ ![x]", "é 😀", "plain"] {
            let label = link_label(t);
            let span = [Span { range: 0..label.len(), style: Style::Link("card:a".into()) }];
            assert_eq!(inline_parse(&inline_render(&label, &span)), Some((label.clone(), span.to_vec())), "{t}");
        }
        assert_eq!(link_label("snake_case"), "snake_case");
    }

    #[test]
    fn written_out_addresses_are_found() {
        let found = |t: &str| web_addresses(t).into_iter().map(|r| t[r].to_string()).collect::<Vec<_>>();
        assert_eq!(found("See https://a.b/c_(d), (http://x.y/z). Or 'https://q.r?s=1&t'!"), ["https://a.b/c_(d)", "http://x.y/z", "https://q.r?s=1&t"]);
        assert!(found("http https:// xhttps://a.b file://c").is_empty());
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
        assert!(MEDIA_EXTENSIONS.iter().all(|e| media_kind(&format!("x.{}", e.to_uppercase())).is_some()));
        for u in ["https://www.youtube.com/watch?v=aqz-KE-bpKQ", "https://youtube.com/watch?list=x&v=aqz-KE-bpKQ&t=3", "https://youtu.be/aqz-KE-bpKQ?si=1", "https://m.youtube.com/shorts/aqz-KE-bpKQ", "https://music.youtube.com/watch?v=aqz-KE-bpKQ", "http://www.youtube.com/live/aqz-KE-bpKQ", "https://www.youtube.com/embed/aqz-KE-bpKQ"] {
            assert_eq!(youtube_id(u), Some("aqz-KE-bpKQ"), "{u}");
        }
        for u in ["https://evil.com/youtube.com/watch?v=aqz-KE-bpKQ", "https://youtube.com.evil.com/watch?v=aqz-KE-bpKQ", "https://youtu.be/short", "https://youtu.be/aqz-KE-bpKQ9", "https://www.youtube.com/playlist?list=PL1", "youtu.be/aqz-KE-bpKQ", "https://youtu.be/aqz-KE-bpKQ \"x"] {
            assert_eq!(youtube_id(u), None, "{u}");
        }
        // A playlist is an ordinary line of text, not a read-only box.
        assert_eq!(parse("https://www.youtube.com/playlist?list=PL1\n").blocks[0].kind, Kind::Text);
    }
}
