//! Reads a project's git branches. It never changes the project, and asks no server.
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
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Repo {
    /// What the others are compared with.
    pub main: String,
    /// Newest commit first.
    pub branches: Vec<Branch>,
}

const FIELDS: &str = "%(refname:lstrip=2)%00%(HEAD)%00%(objectname:short)%00%(committerdate:unix)%00%(worktreepath)%00%(contents:subject)";

fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(folder)
        // Nothing the project itself sets up may run, and nothing may wait for a password.
        .args(["--no-pager", "-c", "core.fsmonitor=false"])
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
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

/// The branches of the project in `folder`.
pub fn read(folder: &Path) -> Result<Repo, String> {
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
    Ok(Repo { main, branches })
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
        assert_eq!(read(&p.join("gone")).unwrap_err(), "The project folder is gone");
        let run = |args: &[&str]| git(p, &[&["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"], args].concat()).unwrap();
        // The temp folder itself may be in a project.
        run(&["init", "-q", "-b", "main"]);
        assert_eq!(read(p).unwrap(), Repo::default(), "nothing is committed yet");
        run(&["commit", "-q", "--allow-empty", "-m", "One"]);
        run(&["switch", "-q", "-c", "work/new thing".replace(' ', "-").as_str()]);
        run(&["commit", "-q", "--allow-empty", "-m", "Two | \u{e9}"]);
        let r = read(p).unwrap();
        assert_eq!(r.main, "main");
        let b = r.branches.iter().find(|b| b.current).unwrap();
        assert_eq!((b.name.as_str(), b.subject.as_str()), ("work/new-thing", "Two | \u{e9}"));
        assert!(b.apart.is_none_or(|a| a == (1, 0)) && b.folder.as_ref().is_some_and(|f| f.is_dir()) && b.when > 0);
        assert!(r.branches.iter().any(|b| b.name == "main" && b.folder.is_none()));
    }
}
