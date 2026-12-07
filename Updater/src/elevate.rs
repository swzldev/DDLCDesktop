//! Re-running the updater with administrator rights, for installs in protected folders
//! such as Program Files.
//!
//! Only the install itself runs elevated, in its own console window. The original
//! (non-elevated) updater waits for it and then does anything that should keep normal
//! rights, such as starting DDLCDesktop again.

use std::ffi::OsString;

use anyhow::Result;

/// Runs this executable again as administrator with `args`, waits for it, and returns
/// its exit code. Fails if the user refuses the UAC prompt.
#[cfg(windows)]
pub fn run_elevated(args: &[OsString]) -> Result<u32> {
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::ffi::OsStrExt;

    use anyhow::{Context, bail};
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_FAILED};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(Some(0)).collect()
    }

    let exe = std::env::current_exe().context("Couldn't find the updater's own path")?;
    let file = wide(exe.as_os_str());
    let params = wide(OsStr::new(&command_line(args)));
    let verb = wide(OsStr::new("runas"));

    // SAFETY: SHELLEXECUTEINFOW is a plain C struct; all-zero is its documented default.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = SW_SHOWNORMAL;

    // SAFETY: every pointer in `info` points into a buffer that outlives the call.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_CANCELLED as i32) {
            bail!("Administrator permission was refused, so DDLCDesktop couldn't be updated.");
        }
        return Err(err).context("Couldn't restart the updater as administrator");
    }
    if info.hProcess.is_null() {
        bail!("Couldn't restart the updater as administrator");
    }

    let mut code = 2u32;
    // SAFETY: hProcess is a valid process handle we own (SEE_MASK_NOCLOSEPROCESS).
    unsafe {
        if WaitForSingleObject(info.hProcess, INFINITE) == WAIT_FAILED
            || GetExitCodeProcess(info.hProcess, &mut code) == 0
        {
            code = 2;
        }
        CloseHandle(info.hProcess);
    }
    Ok(code)
}

#[cfg(not(windows))]
pub fn run_elevated(_args: &[OsString]) -> Result<u32> {
    anyhow::bail!("This folder needs administrator rights. Run the updater with sudo.")
}

/// Joins arguments into a Windows command line that splits back into the same arguments.
#[cfg_attr(not(windows), allow(dead_code))]
fn command_line(args: &[OsString]) -> String {
    args.iter()
        .map(|a| quote(&a.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Quotes one argument following the `CommandLineToArgvW` rules.
fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    // Backslashes before the closing quote must be doubled.
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_like_windows_expects() {
        assert_eq!(quote("install"), "install");
        assert_eq!(quote(""), "\"\"");
        assert_eq!(
            quote(r"C:\Program Files\DDLCDesktop"),
            r#""C:\Program Files\DDLCDesktop""#
        );
        assert_eq!(quote(r"C:\My Games\"), r#""C:\My Games\\""#);
        assert_eq!(quote(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(
            command_line(&["install".into(), "2.1.0".into(), r"C:\a b".into()]),
            r#"install 2.1.0 "C:\a b""#
        );
    }
}
