use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::path::Path;
use tauri::WebviewWindow;

/// Known fixed unpacked extension ID (derived from public key in probes/gemini-web-extension/manifest.json)
/// so Native Messaging works out-of-the-box without editing IDs manually.
pub const DEFAULT_EXTENSION_ID: &str = "lmbojenjjnaghlpkbeablkaaoppfmhkk";

/// Configure window so clicking the puppy or showing bubbles NEVER steals focus from IDE/Browser,
/// unless `interactive_input` is true (when user opens the mini chat/@Gemini input box).
pub fn apply_non_activating_window_style(window: &WebviewWindow, interactive_input: bool) {
    let _ = window.set_always_on_top(true);
    let _ = window.set_visible_on_all_workspaces(true);
    let _ = window.set_skip_taskbar(true);

    #[cfg(target_os = "windows")]
    {
        if let Ok(handle) = window.window_handle() {
            if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                let hwnd = win32.hwnd.get() as isize;
                unsafe {
                    win32_ffi::set_noactivate_toolwindow(hwnd, !interactive_input);
                }
            }
        }
        if interactive_input {
            let _ = window.set_focusable(true);
            let _ = window.set_focus();
        } else {
            let _ = window.set_focusable(false);
        }
    }

    #[cfg(target_os = "macos")]
    {
        if interactive_input {
            let _ = window.set_focusable(true);
            let _ = window.set_focus();
        } else {
            let _ = window.set_focusable(false);
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = window.set_focusable(interactive_input);
        if interactive_input {
            let _ = window.set_focus();
        }
    }
}

/// Returns global cursor coordinates in physical pixels on Windows, or logical screen points on macOS.
/// Requires ZERO Accessibility or Input Monitoring permissions on both macOS and Windows.
pub fn get_cursor_pos_for_window(window: &WebviewWindow) -> Option<(f64, f64)> {
    let outer_pos = window.outer_position().ok()?;
    let outer_size = window.outer_size().ok()?;
    let scale = window.scale_factor().unwrap_or(1.0);

    #[cfg(target_os = "windows")]
    {
        let (cx, cy) = unsafe { win32_ffi::get_cursor_pos()? };
        let rel_x = (cx - outer_pos.x) as f64 / (outer_size.width.max(1) as f64);
        let rel_y = (cy - outer_pos.y) as f64 / (outer_size.height.max(1) as f64);
        let _ = scale;
        return Some((rel_x, rel_y));
    }

    #[cfg(target_os = "macos")]
    {
        // CoreGraphics CGEventGetLocation returns global screen points from top-left of primary display.
        // Tauri outer_position() / outer_size() are physical pixels (`points * scale`).
        let (pt_x, pt_y) = unsafe { macos_ffi::get_cursor_location_points()? };
        let win_x_pts = outer_pos.x as f64 / scale;
        let win_y_pts = outer_pos.y as f64 / scale;
        let win_w_pts = (outer_size.width.max(1) as f64) / scale;
        let win_h_pts = (outer_size.height.max(1) as f64) / scale;
        let rel_x = (pt_x - win_x_pts) / win_w_pts;
        let rel_y = (pt_y - win_y_pts) / win_h_pts;
        return Some((rel_x, rel_y));
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (outer_pos, outer_size, scale);
        None
    }
}

/// Returns `(owner_app_name, window_title)` of the current foreground window for Level 2 detection.
pub fn get_foreground_window_info() -> Option<(String, String)> {
    #[cfg(target_os = "windows")]
    {
        return unsafe { win32_ffi::get_foreground_title() };
    }

    #[cfg(target_os = "macos")]
    {
        return macos_ffi::get_frontmost_window_info();
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

/// Writes user-level Chrome / Edge / Brave / Arc Native Messaging Host manifests so the MV3
/// Gemini Web Extension can talk over OS stdio (`chrome.runtime.connectNative("com.pawlink.bridge")`)
/// with zero network stack involvement and automatic MV3 Service Worker keep-alive.
pub fn ensure_native_messaging_manifests(exe_path: &Path, custom_ext_id: Option<&str>) {
    let host_name = "com.pawlink.bridge";
    let mut origins = vec![format!("chrome-extension://{}/", DEFAULT_EXTENSION_ID)];
    if let Some(id) = custom_ext_id {
        let trimmed = id.trim();
        if !trimmed.is_empty() && trimmed != DEFAULT_EXTENSION_ID {
            origins.push(format!("chrome-extension://{}/", trimmed));
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = dirs::home_dir() {
            // Create a tiny wrapper script passing `--native-messaging-host` because Chrome
            // executes `path` directly without extra arguments in the JSON manifest.
            let app_support = home.join("Library/Application Support/PawLink");
            let _ = std::fs::create_dir_all(&app_support);
            let wrapper_path = app_support.join("pawlink-nm-host.sh");
            let script = format!(
                "#!/bin/sh\nexec \"{}\" --native-messaging-host \"$@\"\n",
                exe_path.display()
            );
            if std::fs::write(&wrapper_path, script).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(
                        &wrapper_path,
                        std::fs::Permissions::from_mode(0o755),
                    );
                }
                let manifest_json = serde_json::json!({
                    "name": host_name,
                    "description": "PawLink Gemini Web Native Messaging Bridge",
                    "path": wrapper_path.to_string_lossy(),
                    "type": "stdio",
                    "allowed_origins": origins,
                });
                let browser_dirs = [
                    "Library/Application Support/Google/Chrome/NativeMessagingHosts",
                    "Library/Application Support/Microsoft Edge/NativeMessagingHosts",
                    "Library/Application Support/BraveSoftware/Brave-Browser/NativeMessagingHosts",
                    "Library/Application Support/Arc/User Data/NativeMessagingHosts",
                ];
                if let Ok(pretty) = serde_json::to_string_pretty(&manifest_json) {
                    for rel in browser_dirs {
                        let dir = home.join(rel);
                        if std::fs::create_dir_all(&dir).is_ok() {
                            let _ = std::fs::write(dir.join(format!("{}.json", host_name)), &pretty);
                        }
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(data_dir) = dirs::data_local_dir() {
            let paw_dir = data_dir.join("PawLink");
            let _ = std::fs::create_dir_all(&paw_dir);
            let wrapper_bat = paw_dir.join("pawlink-nm-host.bat");
            let bat_content = format!(
                "@echo off\r\n\"{}\" --native-messaging-host %*\r\n",
                exe_path.display()
            );
            if std::fs::write(&wrapper_bat, bat_content).is_ok() {
                let manifest_path = paw_dir.join(format!("{}.json", host_name));
                let manifest_json = serde_json::json!({
                    "name": host_name,
                    "description": "PawLink Gemini Web Native Messaging Bridge",
                    "path": wrapper_bat.to_string_lossy(),
                    "type": "stdio",
                    "allowed_origins": origins,
                });
                if let Ok(pretty) = serde_json::to_string_pretty(&manifest_json) {
                    if std::fs::write(&manifest_path, pretty).is_ok() {
                        use std::os::windows::process::CommandExt;
                        const CREATE_NO_WINDOW: u32 = 0x08000000;
                        let reg_keys = [
                            format!("HKCU\\Software\\Google\\Chrome\\NativeMessagingHosts\\{}", host_name),
                            format!("HKCU\\Software\\Microsoft\\Edge\\NativeMessagingHosts\\{}", host_name),
                            format!("HKCU\\Software\\BraveSoftware\\Brave-Browser\\NativeMessagingHosts\\{}", host_name),
                        ];
                        for key in reg_keys {
                            let _ = std::process::Command::new("reg")
                                .args([
                                    "add",
                                    &key,
                                    "/ve",
                                    "/t",
                                    "REG_SZ",
                                    "/d",
                                    &manifest_path.to_string_lossy(),
                                    "/f",
                                ])
                                .creation_flags(CREATE_NO_WINDOW)
                                .status();
                        }
                    }
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod win32_ffi {
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TOOLWINDOW: isize = 0x00000080;
    const WS_EX_NOACTIVATE: isize = 0x08000000;
    const WS_EX_APPWINDOW: isize = 0x00040000;

    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(lpPoint: *mut Point) -> i32;
        fn GetForegroundWindow() -> isize;
        fn GetWindowTextW(hWnd: isize, lpString: *mut u16, nMaxCount: i32) -> i32;
        fn GetWindowLongPtrW(hWnd: isize, nIndex: i32) -> isize;
        fn SetWindowLongPtrW(hWnd: isize, nIndex: i32, dwNewLong: isize) -> isize;
    }

    pub unsafe fn get_cursor_pos() -> Option<(i32, i32)> {
        let mut pt = Point { x: 0, y: 0 };
        if GetCursorPos(&mut pt) != 0 {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }

    pub unsafe fn set_noactivate_toolwindow(hwnd: isize, enable_noactivate: bool) {
        let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let mut next = (cur | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
        if enable_noactivate {
            next |= WS_EX_NOACTIVATE;
        } else {
            next &= !WS_EX_NOACTIVATE;
        }
        if next != cur {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        }
    }

    pub unsafe fn get_foreground_title() -> Option<(String, String)> {
        let hwnd = GetForegroundWindow();
        if hwnd == 0 {
            return None;
        }
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len <= 0 {
            return None;
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        Some((String::new(), title))
    }
}

#[cfg(target_os = "macos")]
mod macos_ffi {
    use std::ffi::c_void;
    use std::process::Command;

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventCreate(source: *const c_void) -> *mut c_void;
        fn CGEventGetLocation(event: *const c_void) -> CGPoint;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    pub unsafe fn get_cursor_location_points() -> Option<(f64, f64)> {
        let event = CGEventCreate(std::ptr::null());
        if event.is_null() {
            return None;
        }
        let pt = CGEventGetLocation(event);
        CFRelease(event);
        Some((pt.x, pt.y))
    }

    /// Lightweight frontmost app + window title query (runs every 3s in background thread).
    /// Queries System Events cleanly; if Accessibility is not granted, still returns the frontmost
    /// application name without failing or blocking.
    pub fn get_frontmost_window_info() -> Option<(String, String)> {
        let script = r#"
            tell application "System Events"
                set frontApp to first application process whose frontmost is true
                set appName to name of frontApp
                set winTitle to ""
                try
                    set winTitle to name of front window of frontApp
                end try
                return appName & "|||" & winTitle
            end tell
        "#;
        let out = Command::new("osascript").arg("-e").arg(script).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let mut parts = text.splitn(2, "|||");
        let app_name = parts.next().unwrap_or("").trim().to_string();
        let win_title = parts.next().unwrap_or("").trim().to_string();
        if app_name.is_empty() && win_title.is_empty() {
            None
        } else {
            Some((app_name, win_title))
        }
    }
}
