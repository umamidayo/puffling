//! The boards of one's team: the connection to their server, and what belongs to Windows.
pub mod key;
pub mod line;

use iced::Subscription;
use iced::futures::SinkExt;
use kanban_core::cloud::share;
use kanban_core::model::Author;
use kanban_core::store::Store;
use line::{Handle, Say};
use std::ffi::c_void;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::{BOOLEAN, HANDLE};
use windows_sys::Win32::NetworkManagement::IpHelper::{CancelMibChangeNotify2, NotifyNetworkConnectivityHintChange};
use windows_sys::Win32::Networking::WinSock::NL_NETWORK_CONNECTIVITY_HINT;

/// Keeps the cloud folder connected for as long as the app runs.
pub fn subscription(folder: PathBuf, aside: PathBuf) -> Subscription<Say> {
    Subscription::run_with((folder, aside), |(folder, aside)| {
        let (folder, aside) = (folder.clone(), aside.clone());
        iced::stream::channel(16, async move |mut out| {
            let (handle, orders) = line::handle();
            let _network = Network::watch(handle);
            let (say, mut said) = tokio::sync::mpsc::unbounded_channel();
            let keys = key::Kept::of(&folder);
            tokio::join!(line::run(folder, aside, keys, orders, say), async {
                while let Some(s) = said.recv().await {
                    let _ = out.send(s).await;
                }
            });
        })
    })
}

/// `kanban cloud join <link> <name>`, `kanban cloud share <board>` and `kanban cloud ask <json>`.
/// shortcut: for trying it out; both go, and `cloud open` too, once the app has screens for this.
pub fn command(args: &[String]) -> Result<String, String> {
    let prefs = crate::paths::prefs_dir();
    let (folder, aside) = (crate::paths::cloud_dir(&prefs), crate::paths::aside_dir(&prefs));
    let keys = key::Kept::of(&folder);
    let wait = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| e.to_string())?;
    match args {
        [what, link, name] if what == "join" => {
            let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Computer".into());
            wait.block_on(line::join(folder, aside, link, name, &computer, &keys))?;
            Ok("You're in. `kanban cloud open` shows your team's boards".into())
        }
        [what, board] if what == "share" => {
            let store = Store::open(crate::paths::data_dir(), Author::User).map_err(|e| e.to_string())?;
            let boards = store.list_boards().map_err(|e| e.to_string())?;
            let (id, _) = boards.iter().find(|(id, name)| id == board || name == board).ok_or("There's no board with that name")?;
            wait.block_on(line::ask_all(folder, aside, share(&store, id)?, &keys))?;
            Ok("Your team has a copy of it now".into())
        }
        // Such as inviting or removing someone.
        [what, ask] if what == "ask" => {
            let ask = serde_json::from_str(ask).map_err(|e| e.to_string())?;
            wait.block_on(line::ask_all(folder, aside, vec![ask], &keys)).map(|said| said.to_string())
        }
        _ => Err("usage: kanban cloud join <link> <name>, kanban cloud share <board>, kanban cloud ask <json>, kanban cloud open".into()),
    }
}

/// Tells a line once, and then whenever Windows says that the network changed, until it's dropped.
pub struct Network {
    signal: HANDLE,
    /// Windows has its address.
    line: *mut Handle,
}

// SAFETY: the pointer is only used by Windows' threads, and a `Handle` can be used from any.
unsafe impl Send for Network {}

unsafe extern "system" fn changed(line: *const c_void, _: NL_NETWORK_CONNECTIVITY_HINT) {
    // SAFETY: it lives until after the signal is cancelled.
    unsafe { &*line.cast::<Handle>() }.try_now();
}

impl Network {
    pub fn watch(line: Handle) -> Network {
        let mut n = Network { signal: 0, line: Box::into_raw(Box::new(line)) };
        // SAFETY: both live as long as the signal. If it can't be had, the line just waits its usual time.
        unsafe { NotifyNetworkConnectivityHintChange(Some(changed), n.line.cast(), BOOLEAN::from(true), &mut n.signal) };
        n
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        // SAFETY: cancelling waits for calls that are running, so nobody uses the handle any more.
        unsafe {
            if self.signal != 0 {
                CancelMibChangeNotify2(self.signal);
            }
            drop(Box::from_raw(self.line));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use line::{Order, handle};
    use std::time::Duration;

    #[tokio::test]
    async fn windows_says_when_the_network_changes() {
        let (line, mut orders) = handle();
        for _ in 0..50 {
            drop(Network::watch(line.clone()));
        }
        while orders.try_recv().is_ok() {}
        let network = Network::watch(line);
        let told = tokio::time::timeout(Duration::from_secs(5), orders.recv()).await;
        assert!(matches!(told, Ok(Some(Order::Now))));
        drop(network);
    }

    /// By hand, as it needs the internet: a web page's refusal shows that Windows' encryption works.
    #[tokio::test]
    #[ignore = "needs the internet; run by hand"]
    async fn encryption_works() {
        let said = line::connect("https://example.com").await.unwrap_err();
        assert!(said.contains("HTTP error"), "{said}");
    }
}
