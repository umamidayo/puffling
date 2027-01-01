//! New versions: looks for one on GitHub, and on a click fetches its installer, which puts it in place and opens it.
use super::{App, Message, blocking};
use crate::theme::tok;
use crate::widgets::controls::{message, small};
use iced::{Element, Task};
use std::path::{Path, PathBuf};

const LATEST: &str = "https://api.github.com/repos/umamidayo/puffling/releases/latest";
/// Only files of our own releases are ever fetched and run.
const FILES: &str = "https://github.com/umamidayo/puffling/releases/download/";
const INSTALLER: &str = "Puffling-Setup.exe";
/// The message about it, among the others.
pub const TOAST: u64 = u64::MAX;
/// The folders that installers are fetched into start with this.
const TEMP: &str = "puffling-update-";

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    url: String,
    size: u64,
}

#[derive(Default)]
pub struct State {
    found: Option<Release>,
    /// What the message says.
    words: String,
    fetching: bool,
    /// The version that was put away.
    later: Option<String>,
    /// What "Look now" found out.
    pub said: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// `true`: someone asked, so the answer is told either way.
    Look(bool),
    Looked(bool, Result<Option<Release>, String>),
    Get,
    Got(Result<PathBuf, String>),
    Later,
}

/// `1.2.3` as numbers, also with a `v` before it.
fn parts(v: &str) -> Option<[u32; 3]> {
    let mut n = v.trim_start_matches('v').split('.').map(|p| p.parse().ok());
    let v = [n.next()??, n.next()??, n.next()??];
    n.next().is_none().then_some(v)
}

/// The release GitHub tells of, if it's newer than `now`.
fn newer(json: &str, now: &str) -> Result<Option<Release>, String> {
    let odd = || "GitHub gave an answer that Puffling doesn't understand".to_string();
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| odd())?;
    let version = v["tag_name"].as_str().and_then(parts).ok_or_else(odd)?;
    if Some(version) <= parts(now) {
        return Ok(None);
    }
    let file = v["assets"].as_array().into_iter().flatten().find(|a| a["name"] == INSTALLER);
    let release = file.and_then(|a| Some(Release { version: version.map(|n| n.to_string()).join("."), url: a["browser_download_url"].as_str()?.into(), size: a["size"].as_u64()? }));
    release.filter(|r| r.url.starts_with(FILES) && !r.url.contains("..")).map(Some).ok_or_else(odd)
}

fn look(now: &str) -> Result<Option<Release>, String> {
    let dir = fresh()?;
    let to = dir.join("latest.json");
    let got = crate::media::curl(LATEST, "=https", &to, 20, 2_000_000).and_then(|()| std::fs::read_to_string(&to).map_err(|e| e.to_string()));
    let _ = std::fs::remove_dir_all(dir);
    newer(&got?, now)
}

fn fetch(r: &Release) -> Result<PathBuf, String> {
    let dir = fresh()?;
    let to = dir.join(INSTALLER);
    let got = crate::media::curl(&r.url, "=https", &to, 900, 300_000_000).and_then(|()| {
        let whole = std::fs::metadata(&to).is_ok_and(|m| m.len() == r.size) && crate::setup::made_by_us(&to);
        if whole { Ok(()) } else { Err("it arrived damaged".into()) }
    });
    match got {
        Ok(()) => Ok(to),
        Err(e) => {
            let _ = std::fs::remove_dir_all(dir);
            Err(e)
        }
    }
}

/// A new folder of our own in the temp folder, so nobody else's file is there before.
fn fresh() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("{TEMP}{}", kanban_core::ids::new_id()));
    std::fs::create_dir(&dir).map(|()| dir).map_err(|e| e.to_string())
}

/// Takes away installers of earlier updates. One that's still open stays until the next start.
fn tidy(temp: &Path) {
    for d in std::fs::read_dir(temp).into_iter().flatten().flatten().filter(|d| d.file_name().to_string_lossy().starts_with(TEMP)) {
        let _ = std::fs::remove_dir_all(d.path());
    }
}

fn msg(m: Msg) -> Message {
    Message::Update(m)
}

impl App {
    /// At the start: cleans up, then looks, if that's wanted.
    pub(super) fn updates_start(&mut self) -> Task<Message> {
        // Someone's own build has no installer's place to update.
        let wanted = self.prefs.updates && !cfg!(debug_assertions);
        Task::perform(blocking(|| tidy(&std::env::temp_dir())), move |_| wanted).then(|wanted| if wanted { Task::done(msg(Msg::Look(false))) } else { Task::none() })
    }

    pub(super) fn update_msg(&mut self, m: Msg) -> Task<Message> {
        let u = &mut self.updates;
        match m {
            Msg::Look(_) if u.fetching || cfg!(test) => {}
            Msg::Look(asked) => {
                if asked {
                    u.said = Some("Looking…".into());
                }
                return Task::perform(blocking(|| look(env!("CARGO_PKG_VERSION"))), move |r| msg(Msg::Looked(asked, r.unwrap_or_else(|| Err("something went wrong".into())))));
            }
            Msg::Looked(asked, Ok(Some(r))) => {
                if !asked && u.later.as_ref() == Some(&r.version) || u.fetching {
                    return Task::none();
                }
                // Put away once, it stays away until there's another one. Asking brings it back.
                u.said = Some(format!("Puffling {} is out", r.version));
                u.words = format!("Puffling {} is out", r.version);
                u.found = Some(r);
            }
            Msg::Looked(asked, r) => {
                if asked {
                    u.said = Some(r.map_or_else(|e| format!("Couldn't look: {e}"), |_| "This is the newest version".into()));
                }
            }
            Msg::Get => {
                let Some(r) = u.found.clone().filter(|_| !u.fetching) else { return Task::none() };
                u.fetching = true;
                u.words = format!("Fetching Puffling {}…", r.version);
                return Task::perform(blocking(move || fetch(&r)), |r| msg(Msg::Got(r.unwrap_or_else(|| Err("something went wrong".into())))));
            }
            Msg::Got(Err(e)) => {
                u.fetching = false;
                u.words = format!("Couldn't fetch the new version: {e}");
            }
            Msg::Got(Ok(installer)) => {
                u.fetching = false;
                u.words = "The new version is ready".into();
                // What's still being typed is saved first, or keeps the app open.
                if !self.can_leave() {
                    return Task::none();
                }
                if cfg!(test) {
                    return Task::none();
                }
                match std::process::Command::new(&installer).arg("update").current_dir(std::env::temp_dir()).spawn() {
                    Ok(_) => return iced::exit(),
                    Err(e) => self.error(format!("Couldn't start the installer: {e}")),
                }
            }
            Msg::Later => {
                if !u.fetching {
                    u.later = u.found.take().map(|r| r.version);
                }
            }
        }
        Task::none()
    }

    /// The message in the corner, while there's a new version.
    pub(super) fn update_toast(&self) -> Option<(u64, Element<'_, Message>)> {
        let u = &self.updates;
        u.found.as_ref()?;
        let button = (!u.fetching).then(|| small("Update", Some(msg(Msg::Get))));
        Some((TOAST, message("download", tok().accent, &u.words, button, false, msg(Msg::Later))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;

    fn json(tag: &str, url: &str) -> String {
        serde_json::json!({"tag_name": tag, "assets": [{"name": "x.txt"}, {"name": INSTALLER, "size": 5, "browser_download_url": url}]}).to_string()
    }

    #[test]
    fn only_newer_releases_of_ours_count() {
        let ours = format!("{FILES}v0.10.0/{INSTALLER}");
        assert_eq!(newer(&json("v0.10.0", &ours), "0.9.1").unwrap().unwrap().version, "0.10.0");
        assert_eq!(newer(&json("v0.10.0", &ours), "0.10.0"), Ok(None));
        assert_eq!(newer(&json("v0.1.0", &ours), "0.10.0"), Ok(None));
        for bad in [json("nightly", &ours), json("v9.0.0", "https://github.com/someone/else/a.exe"), json("v9.0.0", &format!("{FILES}../../../x")), "{".into(), r#"{"tag_name":"v9.0.0","assets":[]}"#.into()] {
            assert!(newer(&bad, "0.1.0").is_err(), "{bad}");
        }
    }

    #[test]
    fn a_new_version_is_offered_until_put_away() {
        let (_d, mut app) = test_app();
        let _ = app.update(msg(Msg::Looked(false, Err("no".into()))));
        assert!(app.update_toast().is_none() && app.updates.said.is_none(), "only who asks hears of it");
        let r = Release { version: "9.0.0".into(), url: String::new(), size: 1 };
        let _ = app.update(msg(Msg::Looked(false, Ok(Some(r.clone())))));
        assert!(app.update_toast().is_some());
        let _ = app.update(Message::DismissToast(TOAST));
        let _ = app.update(msg(Msg::Looked(false, Ok(Some(r.clone())))));
        assert!(app.update_toast().is_none(), "put away");
        let _ = app.update(msg(Msg::Looked(true, Ok(Some(r)))));
        assert!(app.update(msg(Msg::Get)).units() > 0);
        assert_eq!(app.update(msg(Msg::Get)).units(), 0, "once is enough");
        let _ = app.update(msg(Msg::Got(Err("no net".into()))));
        assert!(app.updates.words.contains("no net") && !app.updates.fetching);
    }

    /// After a release: `cargo test -p kanban the_published -- --ignored`
    #[test]
    #[ignore = "fetches the newest release"]
    fn the_published_release_can_be_fetched() {
        let r = look("0.0.1").unwrap().unwrap();
        let file = fetch(&r).unwrap();
        println!("{} is {} bytes", r.version, r.size);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn old_installers_are_taken_away() {
        let d = tempfile::tempdir().unwrap();
        for f in [format!("{TEMP}a"), "other".into()] {
            std::fs::create_dir(d.path().join(f)).unwrap();
        }
        tidy(d.path());
        assert!(!d.path().join(format!("{TEMP}a")).exists() && d.path().join("other").exists());
    }
}
