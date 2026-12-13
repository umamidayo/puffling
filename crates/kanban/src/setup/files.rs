//! What installing and uninstalling change on the computer. The boards are never touched.
use crate::winnotify::APP_ID;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegDeleteTreeW, RegSetKeyValueW};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_UserProgramFiles, IShellLinkW, KF_FLAG_CREATE, SHGetKnownFolderPath, ShellLink};
use windows::core::{GUID, HSTRING, Interface};

pub const NAME: &str = "Puffling";
/// The installer is the app with this at its end, so it stays an installer whatever its file is called.
const MARK: &[u8] = b"\0puffling-installer";

/// Our license, and those of the libraries inside.
const LICENSES: &str = concat!(include_str!("../../../../LICENSE"), "\n\n", include_str!("../../../../THIRD-PARTY-NOTICES.txt"));
const LICENSES_FILE: &str = "Licenses.txt";

/// Where things go. Tests use their own.
#[derive(Debug, Clone)]
pub struct Places {
    /// The app's own folder.
    pub program: PathBuf,
    pub start_menu: PathBuf,
    pub desktop: PathBuf,
    /// The registry key, under the current user, that everything goes in.
    pub registry: String,
}

impl Places {
    pub fn real() -> Result<Places, String> {
        Ok(Places { program: known(&FOLDERID_UserProgramFiles)?.join(NAME), start_menu: known(&FOLDERID_Programs)?, desktop: known(&FOLDERID_Desktop)?, registry: "Software".into() })
    }

    pub fn exe(&self) -> PathBuf {
        self.program.join(format!("{NAME}.exe"))
    }

    fn links(&self) -> [PathBuf; 2] {
        [&self.start_menu, &self.desktop].map(|d| d.join(format!("{NAME}.lnk")))
    }

    pub fn has_desktop_icon(&self) -> bool {
        self.links()[1].exists()
    }

    /// The entry in Windows' list of installed apps.
    fn app_key(&self) -> String {
        format!("{}\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{NAME}", self.registry)
    }
}

fn known(id: &GUID) -> Result<PathBuf, String> {
    // SAFETY: Windows hands over a nul-terminated string, which is freed after it is copied.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None).map_err(|e| e.message())?;
        let path = p.to_hstring();
        CoTaskMemFree(Some(p.0 as _));
        Ok(PathBuf::from(path.to_os_string()))
    }
}

pub fn is_installer() -> bool {
    std::env::current_exe().is_ok_and(|p| ends_with_mark(&p).unwrap_or(false))
}

fn ends_with_mark(file: &Path) -> std::io::Result<bool> {
    let mut f = std::fs::File::open(file)?;
    f.seek(SeekFrom::End(-(MARK.len() as i64)))?;
    let mut end = [0; MARK.len()];
    f.read_exact(&mut end)?;
    Ok(end == MARK)
}

/// The app itself, without the mark.
fn program() -> Result<Vec<u8>, String> {
    let mut bytes = std::env::current_exe().and_then(std::fs::read).map_err(|e| format!("Couldn't read the installer: {e}"))?;
    if bytes.ends_with(MARK) {
        bytes.truncate(bytes.len() - MARK.len());
    }
    Ok(bytes)
}

/// Writes the installer made of this very program to `to`.
pub fn make_installer(to: &Path) -> Result<(), String> {
    std::fs::write(to, [&program()?, MARK].concat()).map_err(|e| e.to_string())
}

/// Copies this program into place. The answer: is an older copy still running?
pub fn install(p: &Places, desktop_icon: bool) -> Result<bool, String> {
    install_bytes(p, &program()?, desktop_icon)
}

fn install_bytes(p: &Places, program: &[u8], desktop_icon: bool) -> Result<bool, String> {
    let copy = |e: std::io::Error| format!("Couldn't copy the app: {e}");
    std::fs::create_dir_all(&p.program).map_err(copy)?;
    let (exe, new) = (p.exe(), p.program.join(format!("{NAME}.new")));
    std::fs::write(&new, program).map_err(copy)?;
    // A running program can't be overwritten, but it can be renamed.
    let old = p.program.join(format!("{NAME}.old-{}.exe", kanban_core::ids::new_id()));
    let had = exe.exists();
    if had {
        std::fs::rename(&exe, &old).map_err(copy)?;
    }
    if let Err(e) = std::fs::rename(&new, &exe) {
        if had {
            let _ = std::fs::rename(&old, &exe);
        }
        return Err(copy(e));
    }
    std::fs::write(p.program.join(LICENSES_FILE), LICENSES).map_err(copy)?;
    let mut running = false;
    for f in copies(p).into_iter().filter(|f| *f != exe) {
        running |= std::fs::remove_file(f).is_err();
    }

    let [menu, desktop] = p.links();
    link(&menu, &exe)?;
    if desktop_icon {
        link(&desktop, &exe)?;
    } else {
        gone(&desktop)?;
    }

    let (path, key) = (exe.display().to_string(), p.app_key());
    for (name, value) in [
        ("DisplayName", NAME.to_string()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").to_string()),
        ("DisplayIcon", path.clone()),
        ("InstallLocation", p.program.display().to_string()),
        ("UninstallString", format!("\"{path}\" uninstall")),
    ] {
        let wide: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        set(&key, name, REG_SZ.0, &wide)?;
    }
    for (name, value) in [("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", (program.len() / 1024) as u32)] {
        set(&key, name, REG_DWORD.0, &value.to_le_bytes())?;
    }
    Ok(running)
}

pub fn uninstall(p: &Places) -> Result<(), String> {
    // A folder someone works in can't be deleted, and that may be us.
    let _ = std::env::set_current_dir(std::env::temp_dir());
    gone(&p.program.join(LICENSES_FILE))?;
    for f in copies(p) {
        // shortcut: a copy that is running (this one, at least) stays in the temp folder until Windows tidies it up, delete it at once if its 20-odd MB ever matter.
        if std::fs::remove_file(&f).is_err() {
            let away = std::env::temp_dir().join(format!("{NAME}-{}.old", kanban_core::ids::new_id()));
            std::fs::rename(&f, away).map_err(|e| format!("Couldn't remove the app: {e}"))?;
        }
    }
    let _ = std::fs::remove_dir(&p.program);
    for l in p.links() {
        gone(&l)?;
    }
    for key in [format!("{}\\Classes\\AppUserModelId\\{APP_ID}", p.registry), p.app_key()] {
        // SAFETY: the string outlives the call. A missing key is fine.
        unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)); }
    }
    Ok(())
}

/// The app's own files in its folder: the program, and older ones that were still running.
fn copies(p: &Places) -> Vec<PathBuf> {
    let ours = |f: &PathBuf| f.file_name().and_then(|n| n.to_str()).is_some_and(|n| n == format!("{NAME}.exe") || n == format!("{NAME}.new") || n.starts_with(&format!("{NAME}.old-")));
    std::fs::read_dir(&p.program).map(|d| d.flatten().map(|e| e.path()).filter(ours).collect()).unwrap_or_default()
}

fn gone(file: &Path) -> Result<(), String> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't remove {}: {e}", file.display())),
        _ => Ok(()),
    }
}

/// A shortcut at `at` that opens `exe`.
fn link(at: &Path, exe: &Path) -> Result<(), String> {
    // SAFETY: plain COM calls on this thread; every string outlives its call.
    unsafe {
        let ours = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let made = (|| {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.SetPath(&HSTRING::from(exe))?;
            l.cast::<IPersistFile>()?.Save(&HSTRING::from(at), true)
        })();
        if ours {
            CoUninitialize();
        }
        made.map_err(|e: windows::core::Error| format!("Couldn't make a shortcut: {}", e.message()))
    }
}

fn set(key: &str, name: &str, kind: u32, value: &[u8]) -> Result<(), String> {
    // SAFETY: the strings and the value outlive the call.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), kind, Some(value.as_ptr().cast()), value.len() as u32) }
        .ok()
        .map_err(|e| format!("Couldn't add the app to Windows' list: {}", e.message()))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use windows::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};

    /// Temporary folders and a registry key of its own, deleted again with it.
    pub struct Try(#[expect(dead_code, reason = "deletes the folders")] tempfile::TempDir, pub Places);

    impl Drop for Try {
        fn drop(&mut self) {
            // SAFETY: the string outlives the call.
            unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.1.registry)); }
        }
    }

    pub fn places() -> Try {
        let d = tempfile::tempdir().unwrap();
        let at = |n: &str| d.path().join(n);
        let p = Places { program: at("programs").join(NAME), start_menu: at("menu"), desktop: at("desk"), registry: format!("Software\\PufflingTest-{}", kanban_core::ids::new_id()) };
        for dir in [&p.start_menu, &p.desktop] {
            std::fs::create_dir_all(dir).unwrap();
        }
        Try(d, p)
    }

    fn entry(p: &Places, name: &str) -> Option<String> {
        let (mut buf, mut len) = ([0u16; 512], 1024);
        // SAFETY: the buffer is as long as `len` says, in bytes.
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(p.app_key()), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len)) };
        r.is_ok().then(|| String::from_utf16_lossy(&buf[..len as usize / 2 - 1]))
    }

    #[test]
    fn installs_updates_and_uninstalls() {
        let t = places();
        let p = &t.1;
        assert_eq!(install_bytes(p, b"one", true), Ok(false));
        assert_eq!(std::fs::read(p.exe()).unwrap(), b"one");
        assert!(p.links().iter().all(|l| l.exists()));
        assert_eq!(entry(p, "DisplayName").as_deref(), Some("Puffling"));
        assert_eq!(entry(p, "UninstallString").unwrap(), format!("\"{}\" uninstall", p.exe().display()));

        // Someone's own file in that folder is theirs.
        std::fs::write(p.program.join("mine.txt"), "x").unwrap();
        assert_eq!(install_bytes(p, b"two", false), Ok(false));
        assert_eq!(std::fs::read(p.exe()).unwrap(), b"two");
        assert!(p.links()[0].exists() && !p.has_desktop_icon(), "switched off, the desktop icon goes");
        assert_eq!(copies(p), [p.exe()], "nothing is left of the old one");

        assert_eq!(uninstall(p), Ok(()));
        assert!(p.program.join("mine.txt").exists() && !p.exe().exists());
        assert!(!p.links().iter().any(|l| l.exists()));
        assert_eq!(entry(p, "DisplayName"), None);
        std::fs::remove_file(p.program.join("mine.txt")).unwrap();
        assert_eq!(uninstall(p), Ok(()), "twice is fine");
        assert!(!p.program.exists());
    }

    #[test]
    fn a_running_copy_can_be_updated_and_uninstalled() {
        let t = places();
        let p = &t.1;
        let ping = std::fs::read(r"C:\Windows\System32\PING.EXE").unwrap();
        install_bytes(p, &ping, false).unwrap();
        let mut running = std::process::Command::new(p.exe()).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert_eq!(install_bytes(p, b"new", false), Ok(true), "the old one still runs");
        assert_eq!(std::fs::read(p.exe()).unwrap(), b"new");
        assert_eq!(uninstall(p), Ok(()));
        assert!(!p.program.exists());
        running.kill().unwrap();
        running.wait().unwrap();
    }

    #[test]
    fn the_mark_tells_an_installer_from_the_app() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("renamed (1).exe");
        make_installer(&f).unwrap();
        assert!(ends_with_mark(&f).unwrap());
        assert!(!is_installer());
        let made = std::fs::read(&f).unwrap();
        assert_eq!(made[..made.len() - MARK.len()], program().unwrap());
        std::fs::write(&f, b"tiny").unwrap();
        assert!(ends_with_mark(&f).is_err());
    }
}
