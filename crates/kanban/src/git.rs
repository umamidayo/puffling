//! Reads a project's git branches, commits and changes. It never changes the project, and asks no server.
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq)]
pub struct Branch {
    pub name: String,
    /// Checked out in the project folder itself.
    pub current: bool,
    pub commit: String,
    pub subject: String,
    /// The last commit's time, in Unix seconds.
    pub when: i64,
    /// Where it's checked out: the project folder or a worktree.
    pub folder: Option<PathBuf>,
    /// Commits it has that the main branch doesn't, and the other way around. `None`: unknown.
    pub apart: Option<(u32, u32)>,
    /// How many files in its folder aren't committed yet. `None`: not looked at.
    pub loose: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Repo {
    /// What the others are compared with.
    pub main: String,
    /// Newest commit first.
    pub branches: Vec<Branch>,
    /// The files git knows in the project's folder, from there, with `/`.
    pub files: Vec<String>,
}

impl Repo {
    /// Where `path` is, when only its end may be written: files, or else a folder from the top.
    pub fn places(&self, path: &str) -> Vec<&str> {
        let path = path.replace('\\', "/");
        let path = path.trim_matches('/');
        if let Some(f) = self.files.iter().find(|f| *f == path) {
            return vec![f];
        }
        let found: Vec<&str> = self.files.iter().filter(|f| f.strip_suffix(path).is_some_and(|s| s.ends_with('/'))).map(String::as_str).collect();
        if !found.is_empty() {
            return found;
        }
        let folder = self.files.iter().find(|f| f.strip_prefix(path).is_some_and(|s| s.starts_with('/')));
        folder.map(|f| &f[..path.len()]).into_iter().collect()
    }
}

const FIELDS: &str = "%(refname:lstrip=2)%00%(HEAD)%00%(objectname:short)%00%(committerdate:unix)%00%(worktreepath)%00%(contents:subject)";

fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(folder)
        // Nothing the project itself sets up may run, and nothing may wait for a password.
        .args(["--no-pager", "-c", "core.fsmonitor=false", "-c", "log.showSignature=false", "-c", "core.quotePath=false"])
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("LC_ALL", "C")
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "Git isn't installed on this computer".to_string() } else { format!("Git couldn't start: {e}") })?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    Err(if why.contains("not a git repository") {
        "This folder isn't a git project".into()
    } else if why.contains("dubious ownership") {
        "Git doesn't trust this folder, as another user owns it".into()
    } else {
        format!("Git said: {}", why.lines().next().unwrap_or("nothing").trim_start_matches("fatal: "))
    })
}

/// The branches of the project in `folder`. `loose`: also counts what isn't committed yet, which takes longer.
pub fn read(folder: &Path, loose: bool) -> Result<Repo, String> {
    if !folder.is_dir() {
        return Err("The project folder is gone".into());
    }
    let list = |format: &str| git(folder, &["for-each-ref", "refs/heads", "--sort=-committerdate", &format!("--format={format}")]);
    let mut branches = parse(&list(FIELDS)?);
    let is = |n: &str| branches.iter().any(|b| b.name == n);
    let main = ["main", "master", "trunk"].into_iter().find(|n| is(n)).map(String::from).or_else(|| Some(branches.iter().find(|b| b.current)?.name.clone())).unwrap_or_default();
    // Older gits than 2.41 don't know this, and then it's only not shown.
    if !main.is_empty() && let Ok(all) = list(&format!("%(refname:lstrip=2)%00%(ahead-behind:refs/heads/{main})")) {
        for (name, apart) in all.lines().filter_map(|l| l.split_once('\0')) {
            let apart = apart.split_once(' ').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
            if let Some(b) = branches.iter_mut().find(|b| b.name == name) {
                b.apart = apart;
            }
        }
    }
    if loose {
        std::thread::scope(|s| {
            for b in &mut branches {
                let (folder, loose) = (b.folder.clone(), &mut b.loose);
                if let Some(f) = folder {
                    s.spawn(move || *loose = status(&f).ok().map(|f| f.len()));
                }
            }
        });
    }
    let files = git(folder, &["ls-files", "-z"]).unwrap_or_default().split('\0').filter(|f| !f.is_empty()).map(String::from).collect();
    Ok(Repo { main, branches, files })
}

/// What can be looked at.
#[derive(Debug, Clone, PartialEq)]
pub enum What {
    Branch(String),
    /// By its hash, or the start of it.
    Commit(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Commit {
    pub hash: String,
    pub when: i64,
    pub who: String,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub path: String,
    /// Lines added and removed. `None`: not text, or not known to git yet.
    pub lines: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    /// What a commit says in full.
    pub says: String,
    pub commits: Vec<Commit>,
    pub files: Vec<File>,
    /// Changed in the branch's folder, and not committed yet.
    pub loose: Vec<File>,
    /// Where those files are: the branch's own folder, or else the project's.
    pub folder: PathBuf,
}

/// Whether it can be a commit's hash, as people write them.
pub fn is_hash(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit()) && s.bytes().any(|b| b.is_ascii_digit())
}

/// The full hash of a commit that's here.
pub fn commit(folder: &Path, hash: &str) -> Option<String> {
    // Only a hash gets to git, so nothing else can be asked with it.
    let hash = Some(hash).filter(|h| (4..=40).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    git(folder, &["rev-parse", "--verify", "--quiet", &format!("{hash}^{{commit}}")]).ok().map(|s| s.trim().into())
}

/// Files in the project whose path ends with `path`.
pub fn find(folder: &Path, path: &str) -> Vec<PathBuf> {
    let path = path.replace('\\', "/");
    // `:(glob)` gives these a meaning.
    if path.contains(['*', '?', '[']) {
        return Vec::new();
    }
    let out = git(folder, &["ls-files", "-z", "--", &format!(":(glob)**/{}", path.trim_matches('/'))]).unwrap_or_default();
    out.split('\0').filter(|p| !p.is_empty()).map(|p| folder.join(p.replace('/', "\\"))).collect()
}

fn status(folder: &Path) -> Result<Vec<String>, String> {
    let out = git(folder, &["status", "--porcelain", "-z", "--no-renames", "--untracked-files=normal", "--ignore-submodules=dirty"])?;
    Ok(out.split('\0').filter_map(|l| l.get(3..)).map(String::from).collect())
}

/// How many commits are shown at most.
const COMMITS: &str = "-n100";

fn commits(folder: &Path, range: &str) -> Result<Vec<Commit>, String> {
    let out = git(folder, &["log", COMMITS, "--format=%h%x00%ct%x00%an%x00%s", range, "--"])?;
    Ok(out.lines().filter_map(|l| {
        let f: Vec<&str> = l.splitn(4, '\0').collect();
        let [hash, when, who, subject] = f[..] else { return None };
        Some(Commit { hash: hash.into(), when: when.parse().unwrap_or(0), who: who.into(), subject: subject.into() })
    }).collect())
}

/// How git is asked for the changes of `what`. Nothing that the project sets up to show them is run.
fn changes(what: &What, main: &str) -> Vec<String> {
    let mut a: Vec<String> = match what {
        What::Branch(b) => vec!["diff".into(), format!("refs/heads/{main}...refs/heads/{b}")],
        What::Commit(h) => ["show", "--format=", "-m", "--first-parent", h].map(String::from).into(),
    };
    a.splice(1..1, ["--no-ext-diff", "--no-textconv", "--no-renames", "--no-color", "--ignore-submodules=dirty"].map(String::from));
    a
}

fn files(folder: &Path, mut args: Vec<String>) -> Result<Vec<File>, String> {
    args.splice(1..1, ["--numstat", "-z"].map(String::from));
    args.push("--".into());
    let out = git(folder, &args.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(out.split('\0').filter_map(|l| {
        let mut f = l.trim_start_matches('\n').splitn(3, '\t');
        let (add, cut) = (f.next()?.parse().ok(), f.next()?.parse().ok());
        Some(File { path: f.next()?.into(), lines: add.zip(cut) })
    }).collect())
}

/// What isn't committed yet, compared with the last commit.
fn since() -> Vec<String> {
    ["diff", "--no-ext-diff", "--no-textconv", "--no-renames", "--no-color", "--ignore-submodules=dirty", "HEAD"].map(String::from).into()
}

/// What's in a branch or commit.
pub fn look(folder: &Path, what: &What) -> Result<Look, String> {
    let repo = read(folder, false)?;
    match what {
        What::Branch(name) => {
            let b = repo.branches.iter().find(|b| b.name == *name).ok_or_else(|| format!("There's no branch “{name}” here any more"))?;
            let all = format!("refs/heads/{name}");
            let mut l = Look { folder: b.folder.clone().unwrap_or_else(|| folder.into()), ..Look::default() };
            if *name != repo.main {
                l.commits = commits(folder, &format!("refs/heads/{}..{all}", repo.main))?;
                // Without a common start, or when it's all in the main branch, there's nothing to compare.
                l.files = if l.commits.is_empty() { Vec::new() } else { files(folder, changes(what, &repo.main)).unwrap_or_default() };
            }
            if l.commits.is_empty() {
                l.commits = commits(folder, &all)?;
            }
            if let Some(f) = &b.folder {
                let known = files(f, since()).unwrap_or_default();
                l.loose = status(f)?.into_iter().map(|path| File { lines: known.iter().find(|k| k.path == path).and_then(|k| k.lines), path }).collect();
            }
            Ok(l)
        }
        What::Commit(h) => {
            let h = commit(folder, h).ok_or_else(|| format!("There's no commit “{h}” here"))?;
            let says = git(folder, &["show", "--no-patch", "--format=%B", &h, "--"])?.trim().to_string();
            let commits = commits(folder, &h)?.into_iter().take(1).collect();
            Ok(Look { says, commits, files: files(folder, changes(&What::Commit(h), &repo.main))?, loose: Vec::new(), folder: folder.into() })
        }
    }
}

/// The changed lines of one file. `loose`: those that aren't committed yet, in the folder of the branch.
pub fn patch(folder: &Path, what: &What, loose: bool, path: &str) -> Result<String, String> {
    let mut args = match what {
        _ if loose => since(),
        What::Branch(_) => changes(what, &read(folder, false)?.main),
        What::Commit(h) => changes(&What::Commit(commit(folder, h).ok_or("That commit isn't here")?), ""),
    };
    args.splice(1..1, ["-p".to_string()]);
    args.extend(["--".into(), format!(":(top,literal){path}")]);
    let out = git(folder, &args.iter().map(String::as_str).collect::<Vec<_>>())?;
    // What's before the first `@@` only names the file again.
    Ok(out.find("\n@@").map_or(out.as_str(), |i| &out[i + 1..]).trim_end().to_string())
}

fn parse(out: &str) -> Vec<Branch> {
    out.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(6, '\0').collect();
            let [name, head, commit, when, folder, subject] = f[..] else { return None };
            Some(Branch {
                name: name.into(),
                current: head == "*",
                commit: commit.into(),
                subject: subject.into(),
                when: when.parse().unwrap_or(0),
                folder: (!folder.is_empty()).then(|| PathBuf::from(folder.replace('/', "\\"))),
                apart: None,
                loose: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branches_are_read_and_compared() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        assert_eq!(read(&p.join("gone"), false).unwrap_err(), "The project folder is gone");
        let run = |args: &[&str]| git(p, &[&["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"], args].concat()).unwrap();
        // The temp folder itself may be in a project.
        run(&["init", "-q", "-b", "main"]);
        assert_eq!(read(p, true).unwrap(), Repo::default(), "nothing is committed yet");
        run(&["commit", "-q", "--allow-empty", "-m", "One"]);
        run(&["switch", "-q", "-c", "work/new thing".replace(' ', "-").as_str()]);
        run(&["commit", "-q", "--allow-empty", "-m", "Two | \u{e9}"]);
        std::fs::write(p.join("a b.txt"), "1\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "Three\n\nWhy"]);
        std::fs::write(p.join("a b.txt"), "1\n2\n").unwrap();
        std::fs::write(p.join("new.txt"), "x").unwrap();
        let r = read(p, true).unwrap();
        assert_eq!(r.main, "main");
        let b = r.branches.iter().find(|b| b.current).unwrap();
        assert_eq!((b.name.as_str(), b.subject.as_str(), b.loose), ("work/new-thing", "Three", Some(2)));
        assert!(b.apart.is_none_or(|a| a == (2, 0)) && b.folder.as_ref().is_some_and(|f| f.is_dir()) && b.when > 0);
        assert!(r.branches.iter().any(|b| b.name == "main" && b.folder.is_none()));

        let what = What::Branch("work/new-thing".into());
        let l = look(p, &what).unwrap();
        assert_eq!(l.commits.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), ["Three", "Two | \u{e9}"]);
        assert_eq!(l.files, [File { path: "a b.txt".into(), lines: Some((1, 0)) }]);
        assert_eq!(l.loose, [File { path: "a b.txt".into(), lines: Some((1, 0)) }, File { path: "new.txt".into(), lines: None }]);
        assert!(patch(p, &what, false, "a b.txt").unwrap().ends_with("+1"));
        assert!(patch(&l.folder, &what, true, "a b.txt").unwrap().ends_with(" 1\n+2"));
        for (path, at) in [("a b.txt", vec!["a b.txt"]), ("b.txt", vec![]), ("new.txt", vec![])] {
            assert_eq!(r.places(path), at, "{path}");
        }
        let far = Repo { files: ["src/a/x.rs", "src/b/x.rs", "src/b/y.rs"].map(String::from).into(), ..Repo::default() };
        assert_eq!((far.places("x.rs").len(), far.places("b\\y.rs"), far.places("src/b/"), far.places("sr")), (2, vec!["src/b/y.rs"], vec!["src/b"], vec![]));
        let three = look(p, &What::Commit(l.commits[0].hash.clone())).unwrap();
        assert_eq!((three.says.as_str(), three.files.len(), three.commits.len()), ("Three\n\nWhy", 1, 1));
        assert_eq!(look(p, &What::Branch("main".into())).unwrap().commits.len(), 1);
        for bad in ["--output=x", "HEAD", "main", "zzzzzzz", "", "0000000"] {
            assert!(commit(p, bad).is_none() && look(p, &What::Commit(bad.into())).is_err(), "{bad}");
        }
        assert!(look(p, &What::Branch("--all".into())).is_err());
        assert_eq!(find(p, "a b.txt"), [p.join("a b.txt")]);
        assert!(find(p, "*").is_empty() && is_hash("1a2b3c4") && !is_hash("defaced") && !is_hash("12"));
    }
}
