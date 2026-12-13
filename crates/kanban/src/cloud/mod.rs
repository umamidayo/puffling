//! The boards of one's team: the connection to their server, and what belongs to Windows.
pub mod key;
pub mod line;

use line::Handle;
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{BOOLEAN, HANDLE};
use windows_sys::Win32::NetworkManagement::IpHelper::{CancelMibChangeNotify2, NotifyNetworkConnectivityHintChange};
use windows_sys::Win32::Networking::WinSock::NL_NETWORK_CONNECTIVITY_HINT;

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
