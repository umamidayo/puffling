//! Links from pages and cards to files and folders of this computer. Pages are written by AIs and teammates too, so a
//! click must never run anything: folders open in Explorer, documents and plain text in their app, scripts in Notepad,
//! and everything else is only shown in its folder.
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::Command;

/// Opened by whatever Windows opens them with. None of these is run by the app it usually belongs to.
const OPENS: [&str; 41] = [
    "txt", "md", "log", "csv", "tsv", "json", "jsonl", "toml", "yaml", "yml", "ini", "cfg", "rs", "c", "h", "cc", "cpp", "hpp", "cs", "java", "kt", "go", "swift",
    "css", "scss", "sql", "glsl", "wgsl", "hlsl", "vert", "frag", "pdf", "png", "jpg", "jpeg", "gif", "webp", "bmp", "diff", "patch", "lock",
];
/// Text that its usual app may run, so Notepad shows it.
const READS: [&str; 22] = ["py", "pyw", "js", "mjs", "cjs", "ts", "tsx", "jsx", "lua", "luau", "rb", "pl", "php", "sh", "ps1", "psm1", "bat", "cmd", "vbs", "html", "htm", "xml"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum How {
    Folder,
    Open,
    Notepad,
    /// Selected in its folder.
    Show,
}

/// Whether a card's link is to a file or folder. No page has a colon in its title.
pub fn is_file(link: &str) -> bool {
    link.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:"))
}

/// `branch:feature/x`, in a card's links and in pages.
pub fn branch(link: &str) -> Option<&str> {
    link.strip_prefix("branch:").filter(|b| !b.is_empty())
}

/// `commit:1a2b3c4`.
pub fn commit(link: &str) -> Option<&str> {
    link.strip_prefix("commit:").filter(|c| !c.is_empty())
}

/// Whether words written as code may name something of the project: a path, a branch or a commit.
pub fn names(code: &str) -> bool {
    let bare = code.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':');
    let ext = Path::new(bare).extension().is_some_and(|e| { let e = e.to_string_lossy().to_ascii_lowercase(); OPENS.contains(&e.as_str()) || READS.contains(&e.as_str()) });
    let odd = code.contains(|c: char| c.is_whitespace() || "(){}<>\"'=,;*?|".contains(c)) || code.contains("//");
    !odd && (crate::git::is_hash(code) || ext || code.contains('/') && code.len() > 3)
}

/// Whether a link in a page is to a file or folder: `file:` or a plain path, and no other scheme (`mailto:`, `C:` is one letter).
pub fn is_path(url: &str) -> bool {
    let scheme = url.split_once(':').is_some_and(|(s, _)| s.len() > 1 && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) && !s.contains('.'));
    is_file(url) || !scheme && !url.starts_with('#') && !url.is_empty()
}

/// Typed or dropped: a whole Windows path, maybe in quotes.
pub fn typed(s: &str) -> Option<PathBuf> {
    let s = s.trim().trim_matches('"');
    let p = Path::new(s);
    (drive(p) && !s.contains(['\n', '\r', '<', '>', '|', '?', '*', '"'])).then(|| p.to_path_buf())
}

/// `C:\…`, and not a network or device path.
fn drive(p: &Path) -> bool {
    matches!(p.components().next(), Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(_))) && p.has_root()
}

/// The link to `path`: from the project folder when it's in there, so that it fits the project on other computers too.
pub fn link_to(path: &Path, project: Option<&Path>) -> String {
    let inside = project.filter(|p| drive(p)).and_then(|p| {
        let (mut a, b) = (path.components(), p.components());
        // Windows names ignore case.
        for want in b {
            if !a.next()?.as_os_str().eq_ignore_ascii_case(want.as_os_str()) {
                return None;
            }
        }
        Some(a.as_path()).filter(|p| !p.as_os_str().is_empty())
    });
    let (start, path) = inside.map_or(("file:///", path), |p| ("file:", p));
    let mut out = start.to_string();
    for (i, b) in path.to_string_lossy().bytes().enumerate() {
        match b {
            b'\\' | b'/' => out.push('/'),
            b':' if i == 1 && inside.is_none() => out.push(':'),
            b if b.is_ascii_alphanumeric() || b"-._~".contains(&b) => out.push(b as char),
            b => out += &format!("%{b:02X}"),
        }
    }
    out
}

fn decode(s: &str) -> Option<String> {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        if b[i] == b'%' && let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The path a link names, whether or not it's there. Never one of the network: only looking at it would sign in there.
pub fn path_of(link: &str, project: Option<&Path>) -> Result<PathBuf, String> {
    let bare = if is_file(link) { &link[5..] } else { link };
    // A place in the file (`#L10`, `main.rs:12`) is left out.
    let bare = bare.split('#').next().unwrap_or_default();
    let mut s = decode(bare).ok_or("That link is damaged")?.replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\\\") {
        s = rest.into();
    }
    if let Some((head, n)) = s.rsplit_once(':') && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
        s = head.into();
    }
    if s.starts_with('\\') {
        return Err("Links to other computers aren't opened".into());
    }
    let has_drive = s.as_bytes().get(1) == Some(&b':');
    if s.trim().is_empty() || s[if has_drive { 2 } else { 0 }..].contains(':') || s.contains(|c: char| c.is_control() || "<>|?*\"".contains(c)) {
        return Err(format!("“{}” isn't a file or folder", name(link)));
    }
    if has_drive {
        return if drive(Path::new(&s)) { Ok(s.into()) } else { Err(format!("“{s}” isn't a whole path")) };
    }
    let project = project.ok_or("This link starts at the project folder: choose one in Board settings")?;
    Ok(project.join(s))
}

/// What a link is called: the last part of its path.
pub fn name(link: &str) -> String {
    let s = decode(if is_file(link) { &link[5..] } else { link }).unwrap_or_else(|| link.into());
    s.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default().to_string()
}

pub fn how(path: &Path, folder: bool) -> How {
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    match ext.as_str() {
        _ if folder => How::Folder,
        e if OPENS.contains(&e) => How::Open,
        e if READS.contains(&e) => How::Notepad,
        _ => How::Show,
    }
}

/// Opens or shows what a link leads to.
pub fn open(path: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_dir() || m.is_file()).ok_or_else(|| format!("There's nothing at {}", path.display()))?;
    let how = how(path, meta.is_dir());
    if cfg!(test) {
        return Ok(());
    }
    match how {
        How::Open => crate::media::open(path.as_os_str()).or_else(|_| start("explorer.exe", &format!("/select,\"{}\"", path.display()))),
        How::Folder => start("explorer.exe", &format!("\"{}\"", path.display())),
        How::Notepad => start("System32\\notepad.exe", &format!("\"{}\"", path.display())),
        How::Show => start("explorer.exe", &format!("/select,\"{}\"", path.display())),
    }
}

/// Selects a file in its folder in Explorer.
pub fn show(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("There's nothing at {}", path.display()));
    }
    if cfg!(test) { Ok(()) } else { start("explorer.exe", &format!("/select,\"{}\"", path.display())) }
}

/// A program of Windows itself. Paths can't hold a quote, so one in quotes is one argument.
fn start(program: &str, args: &str) -> Result<(), String> {
    let windows = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
    Command::new(windows.join(program)).raw_arg(args).spawn().map(drop).map_err(|e| format!("Couldn't open that: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_lead_back_to_their_path() {
        let project = Path::new("G:\\Work\\My game");
        for (path, link) in [
            ("G:\\work\\my game\\src\\main loop (1).rs", "file:src/main%20loop%20%281%29.rs"),
            ("C:\\a\\é#1.txt", "file:///C:/a/%C3%A9%231.txt"),
            ("G:\\Work\\My game 2\\x", "file:///G:/Work/My%20game%202/x"),
            ("G:\\Work\\My game", "file:///G:/Work/My%20game"),
        ] {
            assert_eq!(link_to(Path::new(path), Some(project)), link);
            assert_eq!(path_of(link, Some(project)).unwrap().to_string_lossy().to_lowercase(), path.to_lowercase());
            // A link in a page must be able to hold it.
            assert!(kanban_core::markdown::inline_parse(&format!("[x]({link})")).is_some());
        }
        assert_eq!(path_of("src/a.rs#L10", Some(project)).unwrap(), project.join("src\\a.rs"));
        assert_eq!(path_of("src/a.rs:12", Some(project)).unwrap(), project.join("src\\a.rs"));
        assert_eq!(path_of("C:/x/a.rs:12", None).unwrap(), Path::new("C:\\x\\a.rs"));
        assert!(path_of("src/a.rs", None).is_err());
        assert_eq!(name("file:///G:/Work/My%20game/"), "My game");
    }

    #[test]
    fn no_link_reaches_the_network_or_a_device() {
        let p = Some(Path::new("G:\\x"));
        for bad in [
            "file://server/share/a.txt", "file:////server/share", "file:///%5C%5Cserver/a", "//server/a", "\\\\server\\a", "%5C%5Cserver%5Ca", "file:///\\\\.\\pipe\\x", "file://///server/a",
            "file:///C:/a.txt:evil.exe", "a.txt::$DATA", "\\a", "C:a.txt", "", "file:", "a\u{0}b", "%00", "a\"b", "file:///?/C:/x",
        ] {
            assert!(path_of(bad, p).is_err(), "{bad}: {:?}", path_of(bad, p));
        }
    }

    #[test]
    fn nothing_is_run() {
        for f in ["a.exe", "a.lnk", "a.msi", "a.scr", "a.url", "a.txt.exe", "a.exe.", "a.txt ", "a", "a.jar", "a.docm", "a.reg", "a.hta", "a.svg"] {
            assert_eq!(how(Path::new(f), false), How::Show, "{f}");
        }
        for f in ["a.py", "a.BAT", "a.ps1", "a.js", "a.html"] {
            assert_eq!(how(Path::new(f), false), How::Notepad, "{f}");
        }
        assert_eq!(how(Path::new("a.RS"), false), How::Open);
        assert_eq!(how(Path::new("a.exe"), true), How::Folder);
        assert!(OPENS.iter().all(|e| !READS.contains(e)));
    }

    #[test]
    fn a_page_tells_paths_from_addresses() {
        for path in ["src/main.rs", "file:a", "FILE:///C:/a", "C:/a", "README.md", "a.b:12"] {
            assert!(is_path(path), "{path}");
        }
        for not in ["https://a.b", "mailto:x@y.z", "javascript:x", "card:1", "#top", ""] {
            assert!(!is_path(not), "{not}");
        }
        for (code, yes) in [("src/a.rs:12", true), ("a.luau", true), ("feature/x", true), ("6b83fef", true), ("nil", false), ("input.set_look", false), ("a / b", false), ("x(a/b)", false), ("https://a.b/c", false), ("//", false)] {
            assert_eq!(names(code), yes, "{code}");
        }
        assert!(typed("\"C:\\a b\\c.txt\"").is_some() && typed("\\\\server\\a").is_none() && typed("C:").is_none() && typed("hello").is_none());
    }
}
