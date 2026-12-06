//! Windows WebView2 memory target control and process-tree working-set trimming.

#[cfg(windows)]
mod imp {
    use std::collections::HashSet;
    use tauri::WebviewWindow;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, SetProcessWorkingSetSize,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    };

    pub fn suspend_for_idle(win: &WebviewWindow) {
        let _ = win.with_webview(|wv| unsafe {
            if let Ok(core) = wv.controller().CoreWebView2() {
                if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                    let _ = core19
                        .SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
                }
            }
        });
    }

    pub fn resume_for_active(win: &WebviewWindow) {
        let _ = win.with_webview(|wv| unsafe {
            if let Ok(core) = wv.controller().CoreWebView2() {
                if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                    let _ = core19
                        .SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
                }
            }
        });
    }

    fn process_name_str(entry: &PROCESSENTRY32W) -> String {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        String::from_utf16_lossy(&entry.szExeFile[..len])
    }

    /// Trims WebView2 child processes; when `include_host_processes` is true (no live controllers),
    /// also trims the Rust host and ViGEm bridge working sets.
    pub fn trim_process_tree(include_host_processes: bool) {
        unsafe {
            if include_host_processes {
                let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
            }

            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE || snap.is_null() {
                return;
            }

            let mut entries: Vec<(u32, u32, bool)> = Vec::with_capacity(256);
            let mut pe = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..std::mem::zeroed()
            };
            if Process32FirstW(snap, &mut pe) != 0 {
                loop {
                    let is_bridge =
                        process_name_str(&pe).eq_ignore_ascii_case("ControlON.ViGEmHost.exe");
                    entries.push((pe.th32ProcessID, pe.th32ParentProcessID, is_bridge));
                    if Process32NextW(snap, &mut pe) == 0 {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);

            let root_pid = std::process::id();
            let mut owned = HashSet::from([root_pid]);
            // Three passes cover ControlON -> msedgewebview2 Browser -> Renderer/GPU/Utility subprocesses.
            for _ in 0..3 {
                let mut added = false;
                for &(pid, ppid, _) in &entries {
                    if owned.contains(&ppid) && owned.insert(pid) {
                        added = true;
                    }
                }
                if !added {
                    break;
                }
            }

            let access = PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION;
            for (pid, _, is_bridge) in entries {
                if pid == root_pid || !owned.contains(&pid) {
                    continue;
                }
                if is_bridge && !include_host_processes {
                    continue;
                }
                let proc_handle = OpenProcess(access, 0, pid);
                if !proc_handle.is_null() {
                    let _ = SetProcessWorkingSetSize(proc_handle, usize::MAX, usize::MAX);
                    let _ = CloseHandle(proc_handle);
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use tauri::WebviewWindow;

    pub fn suspend_for_idle(_win: &WebviewWindow) {}
    pub fn resume_for_active(_win: &WebviewWindow) {}
    pub fn trim_process_tree(_include_host_processes: bool) {}
}

pub use imp::{resume_for_active, suspend_for_idle, trim_process_tree};
