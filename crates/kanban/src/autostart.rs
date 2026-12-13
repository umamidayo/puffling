//! Starting with Windows. `root` is the registry key everything goes in ("Software"; tests use their own).
use std::path::Path;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
use windows::core::HSTRING;

const NAME: &str = "Puffling";
pub const ROOT: &str = "Software";

fn run(root: &str) -> HSTRING {
    format!("{root}\\Microsoft\\Windows\\CurrentVersion\\Run").into()
}

/// Where Task Manager keeps what was switched off there.
fn approved(root: &str) -> HSTRING {
    format!("{root}\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run").into()
}

/// Is it in the list, switched on or not?
pub fn listed(root: &str) -> bool {
    // SAFETY: the strings outlive the call, which only asks whether the value is there.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &run(root), &HSTRING::from(NAME), RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn is_on(root: &str) -> bool {
    let (mut state, mut len) = ([0u8; 12], 12u32);
    // SAFETY: the buffer is as long as `len` says.
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, &approved(root), &HSTRING::from(NAME), RRF_RT_REG_BINARY, None, Some(state.as_mut_ptr().cast()), Some(&mut len)) }.is_ok();
    listed(root) && !(found && state[0] & 1 == 1)
}

/// Puts `exe` in the list. Whether Task Manager has it switched off stays as it is.
pub fn write(root: &str, exe: &Path) -> Result<(), String> {
    let value: Vec<u16> = format!("\"{}\" tray", exe.display()).encode_utf16().chain([0]).collect();
    // SAFETY: the strings and the value outlive the call.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &run(root), &HSTRING::from(NAME), REG_SZ.0, Some(value.as_ptr().cast()), value.len() as u32 * 2) }
        .ok()
        .map_err(|e| format!("Couldn't change what starts with Windows: {}", e.message()))
}

pub fn set(root: &str, exe: &Path, on: bool) -> Result<(), String> {
    // SAFETY: the strings outlive the calls. A missing value is fine.
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &approved(root), &HSTRING::from(NAME));
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &run(root), &HSTRING::from(NAME));
        }
    }
    if on { write(root, exe) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    #[test]
    fn can_be_switched_on_and_off_here_and_in_task_manager() {
        let root = format!("Software\\PufflingTest-{}", kanban_core::ids::new_id());
        let exe = Path::new(r"C:\Some place\Puffling.exe");
        assert!(!is_on(&root));
        set(&root, exe, true).unwrap();
        assert!(is_on(&root));
        let off = [3u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        // SAFETY: the strings and the value outlive the call.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &approved(&root), &HSTRING::from(NAME), REG_BINARY.0, Some(off.as_ptr().cast()), 12) }.ok().unwrap();
        assert!(listed(&root) && !is_on(&root));
        write(&root, exe).unwrap();
        assert!(!is_on(&root), "an update doesn't switch it back on");
        set(&root, exe, true).unwrap();
        assert!(is_on(&root));
        set(&root, exe, false).unwrap();
        assert!(!listed(&root));
        // SAFETY: the string outlives the call.
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&root));
        }
    }
}
