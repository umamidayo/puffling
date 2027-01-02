//! Code snippets: languages, colouring and how they're drawn.
use crate::icons;
use crate::theme::{self, MONO, SOFT, resolve, tok, ts};
use iced::advanced::text::highlighter::{self, Highlighter};
use iced::widget::{Space, button, container, rich_text, row, scrollable, span, text};
use iced::{Alignment, Element, Fill, Font, Padding, Theme};
use std::fmt;
use std::ops::Range;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    PowerShell,
    Bash,
    Git,
    Rust,
    Json,
    Python,
    JavaScript,
    Sql,
    Yaml,
    Lua,
    Shader,
    C,
    Toml,
    Plain,
}

impl Lang {
    pub const ALL: [Lang; 14] = [
        Lang::PowerShell, Lang::Bash, Lang::Git, Lang::Rust, Lang::Json, Lang::Python, Lang::JavaScript, Lang::Sql, Lang::Yaml, Lang::Lua, Lang::Shader, Lang::C,
        Lang::Toml, Lang::Plain,
    ];

    /// The word written after the fence.
    pub fn tag(self) -> &'static str {
        match self {
            Lang::PowerShell => "powershell",
            Lang::Bash => "bash",
            Lang::Git => "git",
            Lang::Rust => "rust",
            Lang::Json => "json",
            Lang::Python => "python",
            Lang::JavaScript => "javascript",
            Lang::Sql => "sql",
            Lang::Yaml => "yaml",
            Lang::Lua => "lua",
            Lang::Shader => "glsl",
            Lang::C => "cpp",
            Lang::Toml => "toml",
            Lang::Plain => "text",
        }
    }

    /// The language a fence tag or file extension names.
    pub fn from_tag(tag: &str) -> Option<Lang> {
        Some(match tag.to_ascii_lowercase().as_str() {
            "powershell" | "ps1" | "psm1" | "pwsh" => Lang::PowerShell,
            "bash" | "sh" | "shell" | "zsh" => Lang::Bash,
            "git" | "diff" => Lang::Git,
            "rust" | "rs" => Lang::Rust,
            "json" | "jsonc" => Lang::Json,
            "python" | "py" => Lang::Python,
            "javascript" | "js" | "mjs" | "ts" | "jsx" | "tsx" | "typescript" => Lang::JavaScript,
            "sql" => Lang::Sql,
            "yaml" | "yml" => Lang::Yaml,
            "lua" | "luau" => Lang::Lua,
            "glsl" | "wgsl" | "hlsl" | "shader" | "gdshader" | "vert" | "frag" | "comp" => Lang::Shader,
            "cpp" | "c" | "h" | "hpp" | "cc" | "c++" | "cs" | "csharp" | "c#" | "java" => Lang::C,
            "toml" | "ini" | "cfg" => Lang::Toml,
            "text" | "txt" => Lang::Plain,
            _ => return None,
        })
    }
}

impl fmt::Display for Lang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Lang::PowerShell => "PowerShell",
            Lang::Bash => "Bash",
            Lang::Git => "Git",
            Lang::Rust => "Rust",
            Lang::Json => "JSON",
            Lang::Python => "Python",
            Lang::JavaScript => "JavaScript",
            Lang::Sql => "SQL",
            Lang::Yaml => "YAML",
            Lang::Lua => "Lua",
            Lang::Shader => "Shader",
            Lang::C => "C, C++, C#",
            Lang::Toml => "TOML",
            Lang::Plain => "Plain text",
        })
    }
}

/// How to colour a snippet: its tag, or a guess when it has none. An unknown tag isn't guessed over.
pub fn lang_for(tag: &str, text: &str) -> Lang {
    if tag.is_empty() { detect(text) } else { Lang::from_tag(tag).unwrap_or(Lang::Plain) }
}

/// PowerShell's usual command verbs, so `my-app` isn't taken for a command.
const VERBS: &[&str] = &[
    "add", "clear", "compare", "compress", "connect", "convert", "convertfrom", "convertto", "copy", "disable", "disconnect", "enable", "enter", "exit",
    "expand", "export", "find", "foreach", "format", "get", "group", "import", "install", "invoke", "join", "measure", "move", "new", "out", "pop", "push",
    "read", "receive", "register", "remove", "rename", "resolve", "restart", "resume", "save", "select", "send", "set", "show", "sort", "split", "start",
    "stop", "suspend", "test", "undo", "uninstall", "unregister", "update", "use", "wait", "where", "write",
];

/// `Get-Item`: a known verb, a dash and a name.
fn is_command(word: &str) -> bool {
    word.split_once('-').is_some_and(|(verb, noun)| VERBS.contains(&verb.to_ascii_lowercase().as_str()) && noun.starts_with(|c: char| c.is_ascii_alphabetic()))
}

/// A line that runs a `Get-Item` style command: at its start or after `|`, `=`, `(`, `{` or `;`, in the
/// usual capitals, so prose and names like `read-only` don't count.
fn runs_command(line: &str) -> bool {
    line.split(['|', '=', '(', '{', ';']).any(|part| {
        let word = part.split_whitespace().next().unwrap_or_default().trim_end_matches([')', '}']);
        is_command(word) && word.split_once('-').is_some_and(|(_, noun)| noun.starts_with(|c: char| c.is_ascii_uppercase()) && !noun.contains(':'))
    })
}

/// The language a piece of text looks like, from its first 50 lines. `Plain` when nothing fits.
pub fn detect(text: &str) -> Lang {
    let lines: Vec<&str> = text.lines().take(50).map(str::trim).filter(|l| !l.is_empty()).collect();
    let Some(first) = lines.first() else { return Lang::Plain };
    let any = |f: &dyn Fn(&str) -> bool| lines.iter().any(|l| f(l));
    let starts = |l: &str, p: &[&str]| p.iter().any(|p| l.starts_with(p));

    if let Some(shebang) = first.strip_prefix("#!") {
        return if shebang.contains("python") {
            Lang::Python
        } else if shebang.contains("pwsh") {
            Lang::PowerShell
        } else if shebang.contains("node") {
            Lang::JavaScript
        } else {
            Lang::Bash
        };
    }
    if any(&|l| starts(l, &["diff --git ", "@@ "])) || lines.iter().all(|l| starts(l, &["git ", "#"])) && any(&|l| l.starts_with("git ")) {
        return Lang::Git;
    }
    // Checked by shape: parsing a large file on every redraw would be slow.
    let mut open = text.trim().chars().filter(|c| !c.is_whitespace());
    let last = text.trim_end().chars().last();
    if let (Some(a), Some(b)) = (open.next(), open.next())
        && (a == '{' && "\"}".contains(b) && last == Some('}') || a == '[' && ("{\"]-".contains(b) || b.is_ascii_digit()) && last == Some(']'))
    {
        return Lang::Json;
    }
    let lower = |l: &str| l.to_ascii_lowercase();
    if any(&|l| {
        !starts(l, &["#", "//", "--", "*"]) && runs_command(l)
            || lower(l).contains("$env:")
            || starts(&lower(l), &["param(", "param ("])
            || l.starts_with('$') && l.contains(" = ")
    }) {
        return Lang::PowerShell;
    }
    if any(&|l| starts(l, &["#version ", "uniform ", "global uniform ", "@vertex", "@fragment", "@compute", "@group(", "var<", "void fragment()", "void vertex()"])) {
        return Lang::Shader;
    }
    if any(&|l| l.starts_with("#include ") || starts(l, &["using ", "namespace "]) && l.ends_with([';', '{'])) {
        return Lang::C;
    }
    if any(&|l| l.starts_with("local ") && (l.contains(" = ") || l.starts_with("local function "))) || any(&|l| l.contains("function") && l.ends_with(')')) && any(&|l| starts(l, &["end"])) {
        return Lang::Lua;
    }
    if any(&|l| section(l).is_some()) && lines.iter().all(|l| l.starts_with('#') || section(l).is_some() || toml_key(l).is_some()) {
        return Lang::Toml;
    }
    if any(&|l| starts(l, &["fn ", "pub ", "impl ", "#["]) || l.contains("let mut ") || l.starts_with("use ") && l.contains("::")) {
        return Lang::Rust;
    }
    if any(&|l| {
        starts(l, &["def ", "class "]) && l.ends_with(':')
            || l.starts_with("elif ")
            || starts(l, &["import ", "from "]) && l.contains("import ") && !l.contains([';', '"', '\'']) && l.split_whitespace().count() <= 4
    }) {
        return Lang::Python;
    }
    if any(&|l| starts(l, &["const ", "let "]) && l.contains(" = ") || l.starts_with("function ") && l.contains('(') || l.contains("=> ") || l.contains("require(")
        || starts(l, &["export default ", "export function ", "export async ", "export const ", "export class ", "export {"])) {
        return Lang::JavaScript;
    }
    let all = lower(&lines.join(" "));
    // `update cards set …`, also over two lines.
    let updates = |l: &str| all.find(l).is_some_and(|at| all[at..].split_whitespace().nth(2) == Some("set"));
    if any(&|l| {
        let l = lower(l);
        starts(&l, &["insert into ", "create table ", "delete from "]) || l.starts_with("select ") && all.contains(" from ") || l.starts_with("update ") && updates(&l)
    }) {
        return Lang::Sql;
    }
    if any(&|l| starts(l, &["sudo ", "apt ", "cd ", "export ", "echo ", "npm ", "cargo ", "git ", "./"])) {
        return Lang::Bash;
    }
    let key = |l: &str| yaml_key(l).is_some();
    if any(&key) && lines.iter().all(|l| key(l) || starts(l, &["- ", "#"])) {
        return Lang::Yaml;
    }
    Lang::Plain
}

/// Where a YAML line's `key` sits, if it has one.
fn yaml_key(line: &str) -> Option<Range<usize>> {
    let start = line.len() - line.trim_start_matches([' ', '-']).len();
    let rest = &line[start..];
    let n = rest.find(": ").or_else(|| rest.trim_end().strip_suffix(':').map(str::len))?;
    (n > 0 && !rest[..n].contains([' ', '"', '\'', '#', '{', '[', ':'])).then_some(start..start + n)
}

/// Where a TOML line's `key` sits, if it has one.
fn toml_key(line: &str) -> Option<Range<usize>> {
    let start = line.len() - line.trim_start().len();
    let key = line[start..].split_once('=')?.0.trim_end();
    (!key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || "_-.\"".contains(c))).then_some(start..start + key.len())
}

/// Where a TOML line's `[section]` sits, if it is one.
fn section(line: &str) -> Option<Range<usize>> {
    let n = run(line, |c| c.is_alphanumeric() || "_-.[]".contains(c));
    (line.starts_with('[') && line[..n].ends_with(']') && line[..n].contains(char::is_alphabetic) && (line[n..].trim().is_empty() || line[n..].trim_start().starts_with('#'))).then_some(0..n)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tok {
    Comment,
    Str,
    Number,
    Keyword,
    Variable,
    Flag,
    Type,
    Call,
    Added,
    Removed,
}

/// What a line leaves open for the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Carry {
    #[default]
    None,
    BlockComment,
    /// A multi-line string, with what closes it.
    Quote(&'static str),
}

#[derive(Default)]
struct Rules {
    line: &'static str,
    /// The line comment only counts at the start of a word (`a#b` isn't one).
    line_at_word: bool,
    block: Option<(&'static str, &'static str)>,
    long: &'static [(&'static str, &'static str)],
    quotes: &'static str,
    words: &'static [&'static str],
    ignore_case: bool,
    vars: bool,
    flags: bool,
    /// `Name` is a type and `name(` a call.
    names: bool,
}

fn rules(lang: Lang) -> Rules {
    match lang {
        Lang::PowerShell => Rules {
            line: "#",
            block: Some(("<#", "#>")),
            long: &[("@\"", "\"@"), ("@'", "'@")],
            quotes: "\"'",
            words: &[
                "if", "else", "elseif", "foreach", "for", "while", "do", "until", "function", "param", "return", "try", "catch", "finally", "throw", "switch", "in", "begin",
                "process", "end", "break", "continue",
            ],
            ignore_case: true,
            vars: true,
            flags: true,
            ..Rules::default()
        },
        Lang::Bash => Rules {
            line: "#",
            line_at_word: true,
            quotes: "\"'",
            words: &[
                "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "until", "case", "esac", "function", "return", "export", "local", "sudo", "cd", "echo",
                "exit", "set", "source",
            ],
            vars: true,
            flags: true,
            ..Rules::default()
        },
        Lang::Git => Rules { line: "#", line_at_word: true, quotes: "\"'", words: &["git"], flags: true, ..Rules::default() },
        Lang::Rust => Rules {
            line: "//",
            block: Some(("/*", "*/")),
            quotes: "\"",
            words: &[
                "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop",
                "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while",
            ],
            names: true,
            ..Rules::default()
        },
        Lang::Json => Rules { quotes: "\"", words: &["true", "false", "null"], ..Rules::default() },
        Lang::Python => Rules {
            line: "#",
            long: &[("\"\"\"", "\"\"\""), ("'''", "'''")],
            quotes: "\"'",
            words: &[
                "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if",
                "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield", "True", "False", "None", "self",
            ],
            names: true,
            ..Rules::default()
        },
        Lang::JavaScript => Rules {
            line: "//",
            block: Some(("/*", "*/")),
            long: &[("`", "`")],
            quotes: "\"'",
            words: &[
                "async", "await", "break", "case", "catch", "class", "const", "continue", "default", "delete", "do", "else", "export", "extends", "false", "finally", "for",
                "from", "function", "if", "import", "in", "instanceof", "interface", "let", "new", "null", "of", "return", "super", "switch", "this", "throw", "true", "try",
                "type", "typeof", "undefined", "var", "while", "yield",
            ],
            names: true,
            ..Rules::default()
        },
        Lang::Sql => Rules {
            line: "--",
            block: Some(("/*", "*/")),
            quotes: "'\"",
            words: &[
                "select", "from", "where", "and", "or", "not", "insert", "into", "values", "update", "set", "delete", "create", "table", "index", "view", "drop", "alter", "add",
                "join", "left", "right", "inner", "outer", "full", "on", "as", "group", "by", "order", "having", "limit", "offset", "union", "all", "distinct", "case", "when",
                "then", "else", "end", "null", "is", "in", "like", "between", "exists", "primary", "key", "foreign", "references", "default", "asc", "desc", "with", "begin",
                "commit", "rollback",
            ],
            ignore_case: true,
            ..Rules::default()
        },
        Lang::Yaml => Rules { line: "#", line_at_word: true, quotes: "\"'", words: &["true", "false", "null"], ..Rules::default() },
        Lang::Lua => Rules {
            line: "--",
            block: Some(("--[[", "]]")),
            long: &[("[[", "]]"), ("`", "`")],
            quotes: "\"'",
            words: &[
                "and", "break", "continue", "do", "else", "elseif", "end", "export", "false", "for", "function", "goto", "if", "in", "local", "nil", "not", "or", "repeat",
                "return", "self", "then", "true", "type", "until", "while",
            ],
            names: true,
            ..Rules::default()
        },
        Lang::Shader => Rules {
            line: "//",
            block: Some(("/*", "*/")),
            quotes: "\"",
            words: &[
                "attribute", "bool", "break", "case", "cbuffer", "const", "continue", "default", "discard", "do", "else", "false", "float", "float2", "float3", "float4",
                "float4x4", "fn", "for", "global", "half", "highp", "if", "in", "inout", "int", "layout", "let", "loop", "lowp", "mat2", "mat3", "mat4", "mediump", "out",
                "override", "precision", "return", "sampler", "sampler2D", "samplerCube", "static", "struct", "switch", "true", "uint", "uniform", "var", "varying", "vec2",
                "vec3", "vec4", "ivec2", "ivec3", "ivec4", "uvec2", "uvec3", "uvec4", "void", "while", "array", "atomic", "f16", "f32", "i32", "u32", "mat3x3", "mat4x4",
                "ptr", "texture_2d", "vec2f", "vec3f", "vec4f", "vec2u", "vec3u", "vec4u", "vec2i", "vec3i", "vec4i",
            ],
            names: true,
            ..Rules::default()
        },
        Lang::C => Rules {
            line: "//",
            block: Some(("/*", "*/")),
            quotes: "\"'",
            words: &[
                "abstract", "async", "auto", "await", "base", "bool", "break", "byte", "case", "catch", "char", "class", "const", "constexpr", "continue", "default", "delete",
                "do", "double", "else", "enum", "explicit", "extends", "extern", "false", "final", "finally", "float", "for", "foreach", "friend", "get", "goto", "if",
                "implements", "import", "in", "inline", "int", "interface", "internal", "is", "long", "namespace", "new", "noexcept", "null", "nullptr", "operator", "out",
                "override", "package", "private", "protected", "public", "readonly", "ref", "return", "sealed", "set", "short", "signed", "sizeof", "static", "string", "struct",
                "super", "switch", "template", "this", "throw", "true", "try", "typedef", "typename", "union", "unsigned", "using", "var", "virtual", "void", "volatile", "while",
            ],
            names: true,
            ..Rules::default()
        },
        Lang::Toml => Rules {
            line: "#",
            long: &[("\"\"\"", "\"\"\""), ("'''", "'''")],
            quotes: "\"'",
            words: &["true", "false"],
            ..Rules::default()
        },
        Lang::Plain => Rules::default(),
    }
}

/// The end of `close` in `s`, skipping escaped characters.
fn find_close(s: &str, close: &str, escape: Option<char>) -> Option<usize> {
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        if Some(c) == escape {
            chars.next();
        } else if s[i..].starts_with(close) {
            return Some(i + close.len());
        }
    }
    None
}

/// The length of the leading run of characters `f` accepts.
fn run(s: &str, f: impl Fn(char) -> bool) -> usize {
    s.find(|c| !f(c)).unwrap_or(s.len())
}

/// Coloured pieces of one line, in order, and what it leaves open.
pub fn tokenize(lang: Lang, carry: Carry, line: &str) -> (Vec<(Range<usize>, Tok)>, Carry) {
    let mut out = Vec::new();
    if lang == Lang::Plain {
        return (out, Carry::None);
    }
    let r = rules(lang);
    let escape = if lang == Lang::PowerShell { '`' } else { '\\' };
    let mut i = 0;
    let open = match carry {
        Carry::None => None,
        Carry::BlockComment => r.block.map(|b| (b.1, Tok::Comment, None)),
        Carry::Quote(q) => Some((q, Tok::Str, Some(escape))),
    };
    if let Some((close, tok, esc)) = open {
        let end = find_close(line, close, esc);
        i = end.unwrap_or(line.len());
        if i > 0 {
            out.push((0..i, tok));
        }
        if end.is_none() {
            return (out, carry);
        }
    } else if lang == Lang::Git && !line.is_empty() {
        let whole = match line.as_bytes()[0] {
            b'+' => Some(Tok::Added),
            b'-' => Some(Tok::Removed),
            _ => ["@@", "diff ", "index "].iter().any(|p| line.starts_with(p)).then_some(Tok::Keyword),
        };
        if let Some(t) = whole {
            return (vec![(0..line.len(), t)], Carry::None);
        }
    } else if lang == Lang::Yaml
        && let Some(key) = yaml_key(line)
    {
        i = key.end;
        out.push((key, Tok::Variable));
    } else if lang == Lang::Toml
        && let Some((r, t)) = section(line).map(|r| (r, Tok::Keyword)).or_else(|| toml_key(line).map(|r| (r, Tok::Variable)))
    {
        i = r.end;
        out.push((r, t));
    }

    let word_char = |c: char| c.is_alphanumeric() || c == '_';
    let mut after_git = false;
    while let Some(c) = line[i..].chars().next() {
        let rest = &line[i..];
        let prev = line[..i].chars().next_back();
        let at_word = prev.is_none_or(char::is_whitespace);

        if let Some((open, close)) = r.block.filter(|b| rest.starts_with(b.0)) {
            let Some(n) = find_close(&rest[open.len()..], close, None) else {
                out.push((i..line.len(), Tok::Comment));
                return (out, Carry::BlockComment);
            };
            out.push((i..i + open.len() + n, Tok::Comment));
            i += open.len() + n;
            continue;
        }
        if !r.line.is_empty() && rest.starts_with(r.line) && (at_word || !r.line_at_word) {
            out.push((i..line.len(), Tok::Comment));
            break;
        }
        if let Some((open, close)) = r.long.iter().find(|l| rest.starts_with(l.0)) {
            let Some(n) = find_close(&rest[open.len()..], close, Some(escape)) else {
                out.push((i..line.len(), Tok::Str));
                return (out, Carry::Quote(close));
            };
            out.push((i..i + open.len() + n, Tok::Str));
            i += open.len() + n;
            continue;
        }
        // `'"'` is a letter, not the start of a string; `'a` alone is a lifetime.
        if lang == Lang::Rust && c == '\'' {
            let n = if rest[1..].starts_with('\\') { rest[2..].chars().next().map(|c| 2 + c.len_utf8()) } else { rest[1..].chars().next().map(|c| 1 + c.len_utf8()) };
            let end = n.and_then(|n| rest[n..].find('\'').filter(|&e| e == 0 || rest[1..].starts_with("\\u{") || rest[1..].starts_with("\\x")).map(|e| n + e + 1));
            if let Some(n) = end {
                out.push((i..i + n, Tok::Str));
            }
            i += end.unwrap_or(1);
            continue;
        }
        // `#include`, `#version`
        if c == '#' && matches!(lang, Lang::C | Lang::Shader) && line[..i].trim().is_empty() {
            let n = 1 + run(&rest[1..], word_char);
            out.push((i..i + n, Tok::Keyword));
            i += n;
            continue;
        }
        // `don't` in YAML isn't a string.
        if r.quotes.contains(c) && !(lang == Lang::Yaml && prev.is_some_and(char::is_alphanumeric)) {
            // Single quotes take everything literally, except in these.
            let esc = (c == '"' || matches!(lang, Lang::Python | Lang::JavaScript | Lang::Lua | Lang::C)).then_some(escape);
            let end = i + 1 + find_close(&rest[1..], &rest[..1], esc).unwrap_or(rest.len() - 1);
            let key = lang == Lang::Json && line[end..].trim_start().starts_with(':');
            out.push((i..end, if key { Tok::Variable } else { Tok::Str }));
            i = end;
            continue;
        }
        if r.vars && c == '$' {
            let n = if rest[1..].starts_with('{') {
                rest.find('}').map_or(rest.len(), |n| n + 1)
            } else {
                let mut n = 1 + run(&rest[1..], word_char);
                // `$env:PATH`
                if lang == Lang::PowerShell && n > 1 && rest[n..].strip_prefix(':').is_some_and(|s| s.starts_with(word_char)) {
                    n += 1 + run(&rest[n + 1..], word_char);
                }
                n
            };
            if n > 1 {
                out.push((i..i + n, Tok::Variable));
            }
            i += n;
            continue;
        }
        if r.flags && c == '-' && at_word && rest.trim_start_matches('-').starts_with(|c: char| c.is_ascii_alphabetic()) {
            let n = run(rest, |c| word_char(c) || c == '-');
            out.push((i..i + n, Tok::Flag));
            i += n;
            continue;
        }
        if c.is_ascii_digit() {
            let n = run(rest, |c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
            out.push((i..i + n, Tok::Number));
            i += n;
            continue;
        }
        if word_char(c) {
            let dashes = matches!(lang, Lang::PowerShell | Lang::Git);
            let n = run(rest, |c| word_char(c) || dashes && c == '-');
            let word = &rest[..n];
            let known = r.words.iter().any(|w| if r.ignore_case { w.eq_ignore_ascii_case(word) } else { *w == word });
            if known && prev != Some('.') || after_git || lang == Lang::PowerShell && is_command(word) {
                out.push((i..i + n, Tok::Keyword));
            } else if r.names && c.is_uppercase() {
                out.push((i..i + n, Tok::Type));
            } else if r.names && rest[n..].starts_with(['(', '!']) && !rest[n..].starts_with("!=") {
                out.push((i..i + n, Tok::Call));
            }
            after_git = lang == Lang::Git && word == "git";
            i += n;
            continue;
        }
        i += c.len_utf8();
    }
    (out, Carry::None)
}

/// Colours code for iced's text editor, line by line.
pub struct CodeHl {
    lang: Lang,
    /// What each line seen so far starts with; the last one is for the next line to colour.
    carry: Vec<Carry>,
}

impl Highlighter for CodeHl {
    type Settings = Lang;
    type Highlight = Tok;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Tok)>;

    fn new(lang: &Lang) -> Self {
        CodeHl { lang: *lang, carry: vec![Carry::None] }
    }

    fn update(&mut self, lang: &Lang) {
        *self = CodeHl::new(lang);
    }

    fn change_line(&mut self, line: usize) {
        self.carry.truncate(line + 1);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let (tokens, next) = tokenize(self.lang, self.carry.last().copied().unwrap_or_default(), line);
        self.carry.push(next);
        tokens.into_iter()
    }

    fn current_line(&self) -> usize {
        self.carry.len() - 1
    }
}

fn color(t: Tok) -> iced::Color {
    match t {
        Tok::Comment => tok().muted,
        Tok::Str | Tok::Added => resolve("green"),
        Tok::Number => resolve("orange"),
        Tok::Keyword => resolve("violet"),
        Tok::Variable => resolve("blue"),
        Tok::Flag | Tok::Type => resolve("cyan"),
        Tok::Call => resolve("yellow"),
        Tok::Removed => resolve("red"),
    }
}

pub fn format(t: &Tok, _: &Theme) -> highlighter::Format<Font> {
    highlighter::Format { color: Some(color(*t)), font: None }
}

/// Every line break as `\n`, also the stray `\r` some tools write: a real one in a page would change
/// how the whole page is read.
pub fn newlines(s: &str) -> String {
    let mut s = s.to_string();
    while s.contains("\r\n") {
        s = s.replace("\r\n", "\n");
    }
    s.replace('\r', "\n")
}

/// shortcut: every autosave logs the page's whole text for undo, so bigger files need a smaller undo record first.
const MAX_FILE: u64 = 200 * 1024;

/// A text file's contents with `\n` line endings and without its final line break; the error is shown to the user.
pub fn read_file(path: &Path) -> Result<String, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let fail = |e: std::io::Error| format!("Couldn't read “{name}”: {e}");
    if std::fs::metadata(path).map_err(fail)?.len() > MAX_FILE {
        return Err(format!("“{name}” is too big for a page (over 200 KB)"));
    }
    let bytes = std::fs::read(path).map_err(fail)?;
    // Windows PowerShell's `>` writes UTF-16.
    let utf16 = |b: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| unit(*c)).collect();
        String::from_utf16(&units).ok().filter(|_| b.len().is_multiple_of(2))
    };
    let text = match bytes.as_slice() {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        b => std::str::from_utf8(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b)).ok().map(str::to_string),
    };
    let text = text.filter(|t| !t.contains('\0')).ok_or_else(|| format!("“{name}” isn't a text file"))?;
    let text = newlines(&text);
    Ok(text.strip_suffix('\n').map(str::to_string).unwrap_or(text))
}

/// Snippets longer than this start folded.
pub const FOLD: usize = 20;
/// Code text size, before the text-size preference.
pub const SIZE: f32 = 13.0;

pub fn line_count(text: &str) -> usize {
    text.split('\n').count()
}

/// How wide the longest line is drawn: Consolas letters are 0.55 of the text size wide.
pub fn width(text: &str) -> f32 {
    let cells = |l: &str| l.chars().map(|c| if c == '\t' { 8 } else if c.is_ascii() { 1 } else { 2 }).sum::<usize>();
    text.split('\n').map(cells).max().unwrap_or(0) as f32 * ts(SIZE) * 0.55
}

/// The line-number column for `n` lines.
pub fn numbers<'a, M: 'a>(n: usize) -> Element<'a, M> {
    let w = n.to_string().len();
    let s: Vec<String> = (1..=n).map(|i| format!("{i:>w$}")).collect();
    text(s.join("\n")).font(MONO).size(ts(SIZE)).color(tok().muted).wrapping(text::Wrapping::None).into()
}

pub fn scroll<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    // Room for the bar, so it never covers the last line.
    crate::widgets::scroll::scroll(scrollable(container(content).padding(Padding::ZERO.bottom(14))).direction(scrollable::Direction::Horizontal(Default::default())).width(Fill))
}

/// One line, coloured, without its line break; and what it leaves open.
pub fn colored<'a>(lang: Lang, carry: Carry, line: &str) -> (Vec<text::Span<'a, ()>>, Carry) {
    let (tokens, next) = tokenize(lang, carry, line);
    let mut spans = Vec::new();
    let mut at = 0;
    for (r, t) in tokens {
        spans.push(span(line[at..r.start].to_string()));
        at = r.end;
        spans.push(span(line[r].to_string()).color(color(t)));
    }
    spans.push(span(line[at..].to_string()));
    (spans, next)
}

/// The first `max_lines` lines, numbered and coloured.
pub fn read_only<'a, M: Clone + 'a>(code: &str, lang: Lang, max_lines: usize) -> Element<'a, M> {
    let mut spans: Vec<text::Span<'a, ()>> = Vec::new();
    let mut carry = Carry::None;
    for (n, line) in code.split('\n').take(max_lines).enumerate() {
        if n > 0 {
            spans.push(span("\n"));
        }
        let (line, next) = colored(lang, carry, line);
        carry = next;
        spans.extend(line);
    }
    let body = rich_text(spans).font(MONO).size(ts(SIZE)).color(tok().text).wrapping(text::Wrapping::None);
    // The numbers stay put while the code scrolls sideways.
    row![numbers(line_count(code).min(max_lines)), scroll(body)].spacing(14).into()
}

/// Language, file name, line count and Copy.
pub fn header<'a, M: Clone + 'a>(lang: Element<'a, M>, file: Option<String>, lines: usize, copy: M) -> Element<'a, M> {
    let small = |s: String, c| text(s).size(ts(11.0)).color(c);
    let copy = button(row![icons::ui("copy", 12.0, SOFT), small("Copy".into(), SOFT)].spacing(5).align_y(Alignment::Center)).padding([3, 7]).style(theme::button_ghost).on_press(copy);
    let count = if lines == 1 { "1 line".into() } else { format!("{lines} lines") };
    let file = file.map(|f| text(f).font(MONO).size(ts(12.0)).color(tok().text));
    row![lang, file, Space::new().width(Fill), small(count, tok().muted), copy].spacing(10).align_y(Alignment::Center).into()
}

/// "Show all N lines" / "Show less" under a long snippet.
pub fn fold_button<'a, M: Clone + 'a>(folded: bool, lines: usize, m: M) -> Element<'a, M> {
    let label = if folded { format!("Show all {lines} lines") } else { "Show less".into() };
    button(text(label).size(ts(12.0)).color(SOFT)).padding([3, 7]).style(theme::button_ghost).on_press(m).into()
}

#[cfg(test)]
mod tests {
    use super::*;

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
            ("local x = 1\nprint(x)", Lang::Lua),
            ("self.on_hit = function(other)\n  other:hurt()\nend", Lang::Lua),
            ("uniform float cell = 1.0;\nvoid fragment() {}", Lang::Shader),
            ("@vertex\nfn main() -> f32 { return 1.0; }", Lang::Shader),
            ("#include <vector>\nint main() {}", Lang::C),
            ("[package]\nname = \"x\"", Lang::Toml),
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
        assert_eq!(Lang::from_tag("cobol"), None);
        assert_eq!(lang_for("cobol", "git status"), Lang::Plain, "an unknown tag isn't guessed over");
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
        assert_eq!(toks(Lang::Rust, "x == '\"' && '\\'' // y"), vec![("'\"'", Tok::Str), ("'\\''", Tok::Str), ("// y", Tok::Comment)]);
        assert_eq!(toks(Lang::Rust, "Vec::from(a!=b, vec![1])"), vec![("Vec", Tok::Type), ("from", Tok::Call), ("vec", Tok::Call), ("1", Tok::Number)]);
        assert_eq!(toks(Lang::Lua, "local a = Color.red:mix('x\\'') -- hi"), vec![("local", Tok::Keyword), ("Color", Tok::Type), ("mix", Tok::Call), ("'x\\''", Tok::Str), ("-- hi", Tok::Comment)]);
        assert_eq!(toks(Lang::Shader, "uniform vec3 a = mix(b);"), vec![("uniform", Tok::Keyword), ("vec3", Tok::Keyword), ("mix", Tok::Call)]);
        assert_eq!(toks(Lang::C, "#include \"a.h\""), vec![("#include", Tok::Keyword), ("\"a.h\"", Tok::Str)]);
        assert_eq!(toks(Lang::Toml, "[a.b] # x"), vec![("[a.b]", Tok::Keyword), ("# x", Tok::Comment)]);
        assert_eq!(toks(Lang::Toml, "my-key = 'v'"), vec![("my-key", Tok::Variable), ("'v'", Tok::Str)]);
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

    /// Finding: everyday words and other languages were taken for PowerShell, Bash or SQL.
    #[test]
    fn detect_is_not_fooled_by_everyday_words() {
        let cases = [
            ("// write-only handle\nfn main() {}", Lang::Rust),
            ("# read-only view\ndef f(x):\n    return x", Lang::Python),
            ("read-only: true\nname: x", Lang::Yaml),
            ("This is read-only for now.\nUse the Get-Item command.", Lang::Plain),
            ("Set-Cookie: a=b\nHost: x y", Lang::Yaml),
            ("export function foo() {\n}", Lang::JavaScript),
            ("export default {\n  a: 1\n}", Lang::JavaScript),
            ("export PATH=/x\nls", Lang::Bash),
            ("Update the docs\nThen set the date", Lang::Plain),
            ("update cards\nset x = 1", Lang::Sql),
            ("ls | Where-Object Name", Lang::PowerShell),
        ];
        for (text, want) in cases { assert_eq!(detect(text), want, "{text}"); }
    }

    #[test]
    fn stray_carriage_returns_become_line_breaks() {
        assert_eq!(newlines("a\r\nb\r\r\nc\rd\ne"), "a\nb\nc\nd\ne");
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("w.txt");
        std::fs::write(&p, "a\r\r\nb\rc\r\r\n").unwrap();
        assert_eq!(read_file(&p).unwrap(), "a\nb\nc");
    }
}
