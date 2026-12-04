//! "Run on boot" support.
//!
//! On Windows this writes the same `HKCU\...\Run\DDLCDesktop` value as the original build
//! (so the existing uninstaller still cleans it up). Other platforms use `auto-launch`.

use anyhow::Result;

const APP_NAME: &str = "DDLCDesktop";

pub fn set_enabled(enabled: bool) -> Result<()> {
    let exe = std::env::current_exe()?;
    imp::set_enabled(&exe.to_string_lossy(), enabled)
}

#[cfg(windows)]
mod imp {
    use super::APP_NAME;
    use anyhow::{Result, bail};
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
        RegOpenKeyExW, RegSetValueExW,
    };

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn set_enabled(exe: &str, enabled: bool) -> Result<()> {
        let key_path = wide(RUN_KEY);
        let name = wide(APP_NAME);
        let mut key: HKEY = std::ptr::null_mut();

        // SAFETY: plain Win32 registry calls with valid, NUL-terminated buffers; the key
        // handle is closed before returning.
        unsafe {
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                key_path.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut key,
            ) != ERROR_SUCCESS
            {
                bail!("could not open the Run registry key");
            }

            let status = if enabled {
                // Quote the path so it survives spaces.
                let value = wide(&format!("\"{exe}\""));
                RegSetValueExW(
                    key,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    value.as_ptr().cast(),
                    (value.len() * 2) as u32,
                )
            } else {
                match RegDeleteValueW(key, name.as_ptr()) {
                    // Already disabled is not an error.
                    ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
                    other => other,
                }
            };
            RegCloseKey(key);

            if status != ERROR_SUCCESS {
                bail!("registry update failed (code {status})");
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use super::APP_NAME;
    use anyhow::Result;

    pub fn set_enabled(exe: &str, enabled: bool) -> Result<()> {
        let launcher = auto_launch::AutoLaunchBuilder::new()
            .set_app_name(APP_NAME)
            .set_app_path(exe)
            .build()?;
        if enabled {
            launcher.enable()?;
        } else if launcher.is_enabled().unwrap_or(false) {
            launcher.disable()?;
        }
        Ok(())
    }
}
