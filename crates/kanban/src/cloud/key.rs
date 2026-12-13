//! The key to the team's server, in Windows' Credential Manager. Never in a file.
use super::line::Keys;
use std::path::Path;
use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
use windows_sys::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
};

/// A credential by its name, for one cloud folder.
pub struct Kept(Vec<u16>);

impl Kept {
    pub fn of(folder: &Path) -> Kept {
        Kept(format!("Puffling: {}", folder.display()).encode_utf16().chain([0]).collect())
    }
}

impl Keys for Kept {
    fn get(&self) -> Option<String> {
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: the name ends with 0. What Windows gives is only used until it's freed.
        unsafe {
            if CredReadW(self.0.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 {
                return None;
            }
            let c = &*found;
            let bytes = if c.CredentialBlobSize == 0 { &[] } else { std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize) };
            let key = String::from_utf8(bytes.to_vec()).ok();
            CredFree(found.cast());
            key
        }
    }

    fn put(&self, key: Option<&str>) -> Result<(), String> {
        let no = || format!("Windows couldn't keep the key to your team's server: {}", std::io::Error::last_os_error());
        let Some(key) = key else {
            // SAFETY: as above.
            let gone = unsafe { CredDeleteW(self.0.as_ptr(), CRED_TYPE_GENERIC, 0) != 0 || GetLastError() == ERROR_NOT_FOUND };
            return if gone { Ok(()) } else { Err(no()) };
        };
        // SAFETY: zeros are a credential without anything in it.
        let mut c: CREDENTIALW = unsafe { std::mem::zeroed() };
        c.Type = CRED_TYPE_GENERIC;
        // It stays on this computer and doesn't follow the account to others.
        c.Persist = CRED_PERSIST_LOCAL_MACHINE;
        c.TargetName = self.0.as_ptr().cast_mut();
        (c.CredentialBlobSize, c.CredentialBlob) = (key.len() as u32, key.as_ptr().cast_mut());
        // SAFETY: Windows only reads these, and copies them before it returns.
        if unsafe { CredWriteW(&c, 0) } != 0 { Ok(()) } else { Err(no()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_kept_replaced_and_removed() {
        let name = format!("test {}", kanban_core::ids::new_id());
        let kept = || Kept::of(Path::new(&name));
        assert_eq!(kept().get(), None);
        for key in ["one", "two"] {
            kept().put(Some(key)).unwrap();
            assert_eq!(kept().get().as_deref(), Some(key));
        }
        assert_eq!(Kept::of(Path::new("another")).get(), None);
        kept().put(None).unwrap();
        kept().put(None).unwrap();
        assert_eq!(kept().get(), None);
    }
}
