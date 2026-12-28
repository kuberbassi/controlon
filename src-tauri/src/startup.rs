//! Windows startup registration (HKCU Run only) and legacy duplicate cleanup.

use std::path::Path;

pub const AUTOSTART_ARG: &str = "--autostart";
const LEGACY_TRAY_ARG: &str = "--tray";

#[cfg(windows)]
const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const STARTUP_APPROVED_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
#[cfg(windows)]
const VALUE_NAME: &str = "ControlON";
#[cfg(windows)]
const LEGACY_VALUE_NAMES: &[&str] = &["ControlON", "controlon-desktop"];

/// Builds the quoted Windows Run command string for sign-in startup.
pub fn build_run_command(exe_path: &Path) -> String {
    format!("\"{}\" {AUTOSTART_ARG}", exe_path.display())
}

/// Returns true if process argv includes `--autostart` (or legacy `--tray`).
pub fn has_autostart_arg<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|arg| {
        let s = arg.as_ref();
        s == AUTOSTART_ARG || s == LEGACY_TRAY_ARG
    })
}

/// A direct launch always opens the app. Sign-in launches follow the saved style.
pub fn should_show_window(from_startup: bool, start_in_tray: bool) -> bool {
    !from_startup || !start_in_tray
}

#[cfg(windows)]
mod imp {
    use super::{
        build_run_command, LEGACY_VALUE_NAMES, RUN_SUBKEY, STARTUP_APPROVED_SUBKEY, VALUE_NAME,
    };
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE,
        REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    const STARTUP_APPROVED_ENABLED: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    fn encode_wide_z(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn delete_value(root: HKEY, subkey: &str, value: &str) -> Result<(), u32> {
        let subkey_w = encode_wide_z(subkey);
        let value_w = encode_wide_z(value);
        let mut hkey: HKEY = std::ptr::null_mut();
        let open_err =
            unsafe { RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_err != 0 {
            return Err(open_err);
        }
        let del_err = unsafe { RegDeleteValueW(hkey, value_w.as_ptr()) };
        unsafe { RegCloseKey(hkey) };
        if del_err == 0 || del_err == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(del_err)
        }
    }

    fn has_value(root: HKEY, subkey: &str, value: &str) -> Result<bool, u32> {
        let subkey_w = encode_wide_z(subkey);
        let value_w = encode_wide_z(value);
        let mut hkey: HKEY = std::ptr::null_mut();
        let open_err = unsafe { RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if open_err != 0 {
            return Err(open_err);
        }
        let mut cb_data: u32 = 0;
        let query_err = unsafe {
            RegQueryValueExW(
                hkey,
                value_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut cb_data,
            )
        };
        unsafe { RegCloseKey(hkey) };
        match query_err {
            0 => Ok(cb_data > 2),
            e if e == ERROR_FILE_NOT_FOUND => Ok(false),
            e => Err(e),
        }
    }

    fn is_task_manager_enabled(root: HKEY, value: &str) -> Result<bool, u32> {
        let subkey_w = encode_wide_z(STARTUP_APPROVED_SUBKEY);
        let value_w = encode_wide_z(value);
        let mut hkey: HKEY = std::ptr::null_mut();
        let open_err = unsafe { RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(true);
        }
        if open_err != 0 {
            return Err(open_err);
        }
        let mut buf = [0u8; 32];
        let mut cb_data: u32 = buf.len() as u32;
        let query_err = unsafe {
            RegQueryValueExW(
                hkey,
                value_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                &mut cb_data,
            )
        };
        unsafe { RegCloseKey(hkey) };
        if query_err == ERROR_FILE_NOT_FOUND {
            return Ok(true);
        }
        if query_err != 0 {
            return Err(query_err);
        }
        let len = cb_data as usize;
        if len < 8 || len > buf.len() {
            return Ok(true);
        }
        Ok(buf[len - 8..len].iter().all(|b| *b == 0))
    }

    /// Best-effort cleanup of any HKLM Run entries left by older elevated runs.
    /// Returns true if no active HKLM entry remains.
    pub fn cleanup_machine_entries() -> bool {
        for name in LEGACY_VALUE_NAMES {
            if let Err(err) = delete_value(HKEY_LOCAL_MACHINE, RUN_SUBKEY, name) {
                if err != ERROR_ACCESS_DENIED && err != ERROR_FILE_NOT_FOUND {
                    return !has_machine_run_entry();
                }
            }
            let _ = delete_value(HKEY_LOCAL_MACHINE, STARTUP_APPROVED_SUBKEY, name);
        }
        !has_machine_run_entry()
    }

    pub fn has_machine_run_entry() -> bool {
        LEGACY_VALUE_NAMES.iter().any(|name| {
            has_value(HKEY_LOCAL_MACHINE, RUN_SUBKEY, name).unwrap_or(false)
                && is_task_manager_enabled(HKEY_LOCAL_MACHINE, name).unwrap_or(true)
        })
    }

    /// Removes HKLM ControlON startup entries using Windows UAC prompt if needed.
    pub fn remove_machine_entries_elevated() -> Result<(), String> {
        if cleanup_machine_entries() {
            return Ok(());
        }
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        use windows_sys::Win32::UI::{
            Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
            WindowsAndMessaging::SW_HIDE,
        };

        let mut cmds = Vec::new();
        for name in LEGACY_VALUE_NAMES {
            cmds.push(format!(
                "reg.exe delete \"HKLM\\{RUN_SUBKEY}\" /v \"{name}\" /f >nul 2>&1"
            ));
            cmds.push(format!(
                "reg.exe delete \"HKLM\\{STARTUP_APPROVED_SUBKEY}\" /v \"{name}\" /f >nul 2>&1"
            ));
        }
        let args = format!("/c {}", cmds.join(" & "));
        let verb = encode_wide_z("runas");
        let file = encode_wide_z("cmd.exe");
        let params = encode_wide_z(&args);

        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: verb.as_ptr(),
            lpFile: file.as_ptr(),
            lpParameters: params.as_ptr(),
            nShow: SW_HIDE,
            ..unsafe { std::mem::zeroed() }
        };

        let ok = unsafe { ShellExecuteExW(&mut sei) };
        if ok == 0 {
            return Err(
                "Could not request administrator permission to remove duplicate startup entry."
                    .into(),
            );
        }
        if !sei.hProcess.is_null() {
            unsafe {
                WaitForSingleObject(sei.hProcess, 15_000);
                CloseHandle(sei.hProcess);
            }
        }
        if has_machine_run_entry() {
            Err("The system-wide startup entry is still present.".into())
        } else {
            Ok(())
        }
    }

    pub fn set_enabled(enable: bool) -> Result<(), String> {
        configure_registration(enable, true)
    }

    // Repair the path without overriding a startup disable selected in Windows Settings.
    pub fn ensure_registered() -> Result<(), String> {
        configure_registration(true, false)
    }

    fn configure_registration(enable: bool, explicit: bool) -> Result<(), String> {
        // Always clean up legacy HKLM or old value-name entries so duplicates cannot survive.
        let _ = cleanup_machine_entries();
        for legacy in LEGACY_VALUE_NAMES {
            if *legacy != VALUE_NAME {
                let _ = delete_value(HKEY_CURRENT_USER, RUN_SUBKEY, legacy);
                let _ = delete_value(HKEY_CURRENT_USER, STARTUP_APPROVED_SUBKEY, legacy);
            }
        }

        if enable {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Failed to locate app executable: {e}"))?;
            let command = build_run_command(&exe);
            let subkey_w = encode_wide_z(RUN_SUBKEY);
            let value_w = encode_wide_z(VALUE_NAME);
            let cmd_w = encode_wide_z(&command);
            let bytes_len = (cmd_w.len() * std::mem::size_of::<u16>()) as u32;

            let mut hkey: HKEY = std::ptr::null_mut();
            let err = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    subkey_w.as_ptr(),
                    0,
                    std::ptr::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    std::ptr::null(),
                    &mut hkey,
                    std::ptr::null_mut(),
                )
            };
            if err != 0 {
                return Err(format!("Could not open Windows startup key (code {err})."));
            }
            let write_err = unsafe {
                RegSetValueExW(
                    hkey,
                    value_w.as_ptr(),
                    0,
                    REG_SZ,
                    cmd_w.as_ptr().cast::<u8>(),
                    bytes_len,
                )
            };
            unsafe { RegCloseKey(hkey) };
            if write_err != 0 {
                return Err(format!(
                    "Could not write Windows startup entry (code {write_err})."
                ));
            }

            if !explicit {
                return Ok(());
            }

            // Explicitly enabling startup also updates Windows StartupApproved.
            let approved_w = encode_wide_z(STARTUP_APPROVED_SUBKEY);
            let mut approved_key: HKEY = std::ptr::null_mut();
            let approved_open = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    approved_w.as_ptr(),
                    0,
                    KEY_SET_VALUE,
                    &mut approved_key,
                )
            };
            if approved_open == 0 {
                let _ = unsafe {
                    RegSetValueExW(
                        approved_key,
                        value_w.as_ptr(),
                        0,
                        REG_BINARY,
                        STARTUP_APPROVED_ENABLED.as_ptr(),
                        STARTUP_APPROVED_ENABLED.len() as u32,
                    )
                };
                unsafe { RegCloseKey(approved_key) };
            }
            Ok(())
        } else {
            delete_value(HKEY_CURRENT_USER, RUN_SUBKEY, VALUE_NAME)
                .map_err(|code| format!("Could not remove Windows startup entry (code {code})."))?;
            let _ = delete_value(HKEY_CURRENT_USER, STARTUP_APPROVED_SUBKEY, VALUE_NAME);
            Ok(())
        }
    }

    pub fn is_enabled() -> Result<bool, String> {
        let user_enabled = has_value(HKEY_CURRENT_USER, RUN_SUBKEY, VALUE_NAME)
            .map_err(|code| format!("Could not read Windows startup status (code {code})."))?
            && is_task_manager_enabled(HKEY_CURRENT_USER, VALUE_NAME).unwrap_or(true);
        Ok(user_enabled)
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn has_machine_run_entry() -> bool {
        false
    }

    pub fn remove_machine_entries_elevated() -> Result<(), String> {
        Ok(())
    }

    pub fn set_enabled(_enable: bool) -> Result<(), String> {
        Ok(())
    }

    pub fn ensure_registered() -> Result<(), String> {
        Ok(())
    }

    pub fn is_enabled() -> Result<bool, String> {
        Ok(false)
    }
}

pub use imp::{
    ensure_registered, has_machine_run_entry, is_enabled, remove_machine_entries_elevated,
    set_enabled,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn formats_quoted_tray_autostart_command() {
        let cmd = build_run_command(&PathBuf::from(
            r"C:\Users\me\AppData\Local\ControlON\controlon-desktop.exe",
        ));
        assert_eq!(
            cmd,
            "\"C:\\Users\\me\\AppData\\Local\\ControlON\\controlon-desktop.exe\" --autostart"
        );
    }

    #[test]
    fn startup_style_only_applies_to_sign_in_launches() {
        assert!(!should_show_window(true, true));
        assert!(should_show_window(true, false));
        assert!(should_show_window(false, true));
        assert!(should_show_window(false, false));
    }

    #[test]
    fn detects_autostart_and_legacy_tray_flag_exact_match() {
        assert!(has_autostart_arg(["controlon-desktop.exe", "--autostart"]));
        assert!(has_autostart_arg(["controlon-desktop.exe", "--tray"]));
        assert!(!has_autostart_arg(["controlon-desktop.exe"]));
        assert!(!has_autostart_arg([
            "controlon-desktop.exe",
            "--autostart-extra"
        ]));
        assert!(!has_autostart_arg([
            "controlon-desktop.exe",
            "--tray-extra"
        ]));
    }
}
