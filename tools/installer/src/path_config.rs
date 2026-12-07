use crate::error::InstallerError;
use std::path::Path;

/// Maximum length we will write to a single environment value (Windows caps an
/// environment block at 32767 UTF-16 units; keep the user PATH under it).
const MAX_ENV_VALUE: usize = 32767;

/// Result of a PATH change, so the caller can roll it back if a later stage
/// (e.g. `kode doctor`) fails.
pub struct PathChange {
    pub changed: bool,
    pub dir: String,
    #[cfg(target_os = "windows")]
    previous: Option<win::RawValue>,
}

impl PathChange {
    /// Restore the user PATH to the value it had before `add_to_user_path`.
    /// A no-op on non-Windows platforms.
    pub fn rollback(&self) -> Result<(), InstallerError> {
        #[cfg(target_os = "windows")]
        {
            win::restore(&self.previous)?;
        }
        Ok(())
    }
}

/// Normalize a PATH entry for duplicate comparison: trim, drop surrounding
/// quotes, drop trailing separators, and fold case (Windows paths are
/// case-insensitive).
fn normalize(entry: &str) -> String {
    let t = entry.trim().trim_matches('"');
    let t = t.trim_end_matches(['\\', '/']);
    t.to_ascii_lowercase()
}

pub fn is_duplicate(existing_path: &str, dir: &str) -> bool {
    let target = normalize(dir);
    if target.is_empty() {
        return false;
    }
    existing_path.split(';').any(|e| normalize(e) == target)
}

/// Append `dir` to a `;`-separated PATH string unless it is already present.
/// Preserves existing entries and refuses to write an over-long value.
pub fn append_entry(existing_path: &str, dir: &str) -> Result<String, InstallerError> {
    if is_duplicate(existing_path, dir) {
        return Ok(existing_path.to_string());
    }
    let mut out = existing_path.trim_end_matches(';').to_string();
    if !out.is_empty() {
        out.push(';');
    }
    out.push_str(dir);
    let len = out.encode_utf16().count();
    if len > MAX_ENV_VALUE {
        return Err(InstallerError::PathConfig(format!(
            "user PATH would be {len} characters, over the {MAX_ENV_VALUE} limit; \
             shorten it before installing"
        )));
    }
    Ok(out)
}

#[cfg(target_os = "windows")]
mod win {
    use super::*;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    const ENV_KEY: &str = "Environment";
    const PATH_VALUE: &str = "Path";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[derive(Clone)]
    pub struct RawValue {
        ty: REG_VALUE_TYPE,
        bytes: Vec<u8>,
    }

    fn open_key(subkey: &str) -> Result<HKEY, InstallerError> {
        let key = wide(subkey);
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                0,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(InstallerError::PathConfig(format!(
                "could not open HKCU\\{subkey} (error {rc})"
            )));
        }
        Ok(hkey)
    }

    fn open_env() -> Result<HKEY, InstallerError> {
        open_key(ENV_KEY)
    }

    fn read_path(hkey: HKEY, value_name: &str) -> Result<Option<RawValue>, InstallerError> {
        let name = wide(value_name);
        // First ask only for the size.
        let mut ty: REG_VALUE_TYPE = 0;
        let mut len: u32 = 0;
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                name.as_ptr(),
                std::ptr::null(),
                &mut ty,
                std::ptr::null_mut(),
                &mut len,
            )
        };
        if rc == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if rc != ERROR_SUCCESS {
            return Err(InstallerError::PathConfig(format!(
                "could not read user PATH size (error {rc})"
            )));
        }
        let mut buf = vec![0u8; len as usize];
        let mut ty2: REG_VALUE_TYPE = ty;
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                name.as_ptr(),
                std::ptr::null(),
                &mut ty2,
                buf.as_mut_ptr(),
                &mut len,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(InstallerError::PathConfig(format!(
                "could not read user PATH (error {rc})"
            )));
        }
        buf.truncate(len as usize);
        Ok(Some(RawValue { ty: ty2, bytes: buf }))
    }

    fn decode(raw: &RawValue) -> String {
        let mut units: Vec<u16> = raw
            .bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        while units.last() == Some(&0) {
            units.pop();
        }
        String::from_utf16_lossy(&units)
    }

    fn encode(value: &str) -> Vec<u8> {
        value
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(|u| u.to_le_bytes())
            .collect()
    }

    fn write_path(
        hkey: HKEY,
        value_name: &str,
        value: &str,
        ty: REG_VALUE_TYPE,
    ) -> Result<(), InstallerError> {
        let name = wide(value_name);
        let bytes = encode(value);
        let rc = unsafe {
            RegSetValueExW(
                hkey,
                name.as_ptr(),
                0,
                ty,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(InstallerError::PathConfig(format!(
                "could not write user PATH (error {rc})"
            )));
        }
        Ok(())
    }

    fn broadcast_change() {
        let param = wide(ENV_KEY);
        let mut out: usize = 0;
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                param.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                5000,
                &mut out,
            );
        }
    }

    pub fn add_to_user_path(dir: &Path) -> Result<PathChange, InstallerError> {
        let dir_str = dir.to_string_lossy().to_string();
        let hkey = open_env()?;
        let result = (|| {
            let previous = read_path(hkey, PATH_VALUE)?;
            let existing = previous.as_ref().map(decode).unwrap_or_default();
            let next = append_entry(&existing, &dir_str)?;
            if next == existing {
                return Ok(PathChange {
                    changed: false,
                    dir: dir_str.clone(),
                    previous,
                });
            }
            // Preserve REG_SZ/REG_EXPAND_SZ; default to REG_EXPAND_SZ so
            // entries such as `%USERPROFILE%\bin` keep working.
            let ty = match previous.as_ref().map(|r| r.ty) {
                Some(REG_SZ) => REG_SZ,
                _ => REG_EXPAND_SZ,
            };
            write_path(hkey, PATH_VALUE, &next, ty)?;
            broadcast_change();
            Ok(PathChange {
                changed: true,
                dir: dir_str.clone(),
                previous,
            })
        })();
        unsafe {
            RegCloseKey(hkey);
        }
        result
    }

    pub fn restore(previous: &Option<RawValue>) -> Result<(), InstallerError> {
        let hkey = open_env()?;
        let result = (|| match previous {
            Some(raw) => {
                let value = decode(raw);
                write_path(hkey, PATH_VALUE, &value, raw.ty)
            }
            None => {
                let name = wide(PATH_VALUE);
                let rc = unsafe { RegDeleteValueW(hkey, name.as_ptr()) };
                if rc != ERROR_SUCCESS && rc != ERROR_FILE_NOT_FOUND {
                    return Err(InstallerError::PathConfig(format!(
                        "could not remove user PATH during rollback (error {rc})"
                    )));
                }
                Ok(())
            }
        })();
        unsafe {
            RegCloseKey(hkey);
        }
        if result.is_ok() {
            broadcast_change();
        }
        result
    }

    // Windows-only integration test. It writes a throwaway value under
    // HKCU\Software (not the real Environment key) and removes it afterwards,
    // so it never touches the user's PATH.
    #[cfg(all(test, target_os = "windows"))]
    mod registry_tests {
        use super::*;

        const TEST_VALUE: &str = "KodeInstallerTestPath";

        fn cleanup(hkey: HKEY) {
            let name = wide(TEST_VALUE);
            unsafe {
                RegDeleteValueW(hkey, name.as_ptr());
            }
        }

        #[test]
        fn registry_round_trip_is_duplicate_safe() {
            let hkey = open_key("Software").expect("open HKCU\\Software");
            cleanup(hkey);

            // Start from nothing.
            assert!(read_path(hkey, TEST_VALUE).unwrap().is_none());

            let existing = String::new();
            let first = append_entry(&existing, r"C:\Program Files\Kode\bin").unwrap();
            write_path(hkey, TEST_VALUE, &first, REG_EXPAND_SZ).unwrap();

            let raw = read_path(hkey, TEST_VALUE).unwrap().unwrap();
            assert_eq!(decode(&raw), first);

            // Appending the same directory (different case/slashes) must not
            // grow the value.
            let second = append_entry(&decode(&raw), r"c:\program files\kode\bin\").unwrap();
            assert_eq!(second, first);

            cleanup(hkey);
            assert!(read_path(hkey, TEST_VALUE).unwrap().is_none());
            unsafe {
                RegCloseKey(hkey);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub fn add_to_user_path(dir: &Path) -> Result<PathChange, InstallerError> {
    win::add_to_user_path(dir)
}

#[cfg(not(target_os = "windows"))]
pub fn add_to_user_path(_dir: &Path) -> Result<PathChange, InstallerError> {
    Ok(PathChange {
        changed: false,
        dir: _dir.to_string_lossy().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_detection_ignores_case_and_trailing_separators() {
        let path = r"C:\Windows;C:\Program Files\Kode\bin;";
        assert!(is_duplicate(path, r"c:\program files\kode\bin\"));
        assert!(is_duplicate(path, r"C:\WINDOWS"));
        assert!(!is_duplicate(path, r"C:\Program Files\Kode"));
    }

    #[test]
    fn append_preserves_existing_and_adds_once() {
        let existing = r"C:\Windows;C:\Tools";
        let out = append_entry(existing, r"C:\Program Files\Kode\bin").unwrap();
        assert_eq!(out, r"C:\Windows;C:\Tools;C:\Program Files\Kode\bin");
        // Second append is a no-op.
        let again = append_entry(&out, r"c:\program files\kode\bin\").unwrap();
        assert_eq!(again, out);
    }

    #[test]
    fn append_to_empty_path() {
        let out = append_entry("", r"C:\Kode\bin").unwrap();
        assert_eq!(out, r"C:\Kode\bin");
    }

    #[test]
    fn append_refuses_over_long_path() {
        let long = "x".repeat(MAX_ENV_VALUE);
        let err = append_entry(&long, r"C:\Kode\bin").unwrap_err();
        assert!(matches!(err, InstallerError::PathConfig(_)));
    }

    #[test]
    fn quoted_entries_are_treated_as_duplicates() {
        let path = r#""C:\Program Files\Kode\bin";C:\Windows"#;
        assert!(is_duplicate(path, r"C:\Program Files\Kode\bin"));
    }
}
