//! Native Windows system tray icon, close-to-tray lifecycle, DWM popup styling,
//! and single-instance wakeup.
use std::{
    ffi::OsStr,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering},
        mpsc::Sender,
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_ROUND, DwmSetWindowAttribute,
        },
        Gdi::{
            GetDC, GetDeviceCaps, GetMonitorInfoW, LOGPIXELSY, MONITOR_DEFAULTTONEAREST,
            MONITORINFO, MonitorFromPoint, ReleaseDC,
        },
    },
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON},
        Shell::{
            NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
            Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW,
            EnumThreadWindows, FindWindowW, GWL_EXSTYLE, GetCursorPos, GetMessageW,
            GetWindowLongPtrW, GetWindowRect, GetWindowTextW, IDI_APPLICATION, IMAGE_ICON,
            IsIconic, IsWindow, LR_DEFAULTSIZE, LoadIconW, LoadImageW, MSG, PostMessageW,
            PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SW_HIDE, SW_RESTORE, SW_SHOW,
            SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow,
            SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, WM_APP, WM_CLOSE,
            WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW, WS_EX_APPWINDOW,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
        },
    },
};

const TRAY_CLASS: &str = "CodeShiftTrayWindow";
const TRAY_UID: u32 = 1;
const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const WM_APP_SHOW_MAIN: u32 = WM_APP + 2;
const WM_APP_SHUTDOWN: u32 = WM_APP + 3;

pub const POPUP_WIDTH: f32 = 152.0;
pub const POPUP_HEIGHT: f32 = 86.0;

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static CLOSE_TO_TRAY: AtomicBool = AtomicBool::new(true);
static ALLOW_QUIT: AtomicBool = AtomicBool::new(false);
static IS_DARK: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static MENU_TX: OnceLock<Mutex<Option<Sender<(f32, f32)>>>> = OnceLock::new();

const fn colorref(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain([0]).collect()
}

/// If another CodeShift instance is already running, bring its main window to the foreground
/// (even if hidden in the system tray) and return `true`.
pub fn activate_existing_instance() -> bool {
    let class = to_wide(TRAY_CLASS);
    unsafe {
        let existing = FindWindowW(class.as_ptr(), null());
        if existing.is_null() {
            return false;
        }
        PostMessageW(existing, WM_APP_SHOW_MAIN, 0, 0);
        true
    }
}

/// Find a window owned by the current (GPUI UI) thread by exact title.
pub fn find_thread_hwnd_by_title(expected: &str) -> isize {
    struct Search<'a> {
        expected: &'a str,
        exact: isize,
        fallback: isize,
    }
    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> i32 {
        let state = unsafe { &mut *(lparam as *mut Search<'_>) };
        let mut buf = [0u16; 64];
        let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            if title == state.expected {
                state.exact = hwnd as isize;
                return 0;
            }
        }
        if state.fallback == 0 {
            state.fallback = hwnd as isize;
        }
        1
    }

    let mut search = Search {
        expected,
        exact: 0,
        fallback: 0,
    };
    unsafe {
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(callback),
            (&mut search as *mut Search<'_>) as LPARAM,
        );
    }
    if search.exact != 0 {
        search.exact
    } else {
        search.fallback
    }
}

pub fn find_current_thread_main_hwnd() -> isize {
    find_thread_hwnd_by_title("CodeShift")
}

pub fn set_close_to_tray(enabled: bool) {
    CLOSE_TO_TRAY.store(enabled, Ordering::SeqCst);
}

pub fn set_dark_mode(dark: bool) {
    IS_DARK.store(dark, Ordering::SeqCst);
}

pub fn is_dark_mode() -> bool {
    IS_DARK.load(Ordering::SeqCst)
}

pub fn should_allow_close() -> bool {
    ALLOW_QUIT.load(Ordering::SeqCst) || !CLOSE_TO_TRAY.load(Ordering::SeqCst)
}

pub fn hide_main_window() {
    let hwnd = MAIN_HWND.load(Ordering::SeqCst) as HWND;
    if !hwnd.is_null() {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn show_main_window() {
    let hwnd = MAIN_HWND.load(Ordering::SeqCst) as HWND;
    if !hwnd.is_null() {
        unsafe {
            if IsWindow(hwnd) != 0 {
                ShowWindow(hwnd, SW_SHOW);
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
            }
        }
    }
}

/// Request a clean full application exit (bypassing close-to-tray).
pub fn quit_app() {
    ALLOW_QUIT.store(true, Ordering::SeqCst);
    shutdown();
    let main = MAIN_HWND.load(Ordering::SeqCst) as HWND;
    if !main.is_null() {
        unsafe {
            PostMessageW(main, WM_CLOSE, 0, 0);
        }
    }
}

/// Apply native Windows 11 rounded corners, hairline border, and non-activating tool-window
/// style so opening or hovering the tray popup never steals focus from Windows' tray overflow
/// flyout ("显示隐藏的图标") and never appears on the taskbar.
pub fn style_popup_hwnd(hwnd_raw: isize, dark: bool) {
    let hwnd = hwnd_raw as HWND;
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let new_ex = (ex | (WS_EX_TOOLWINDOW as isize) | (WS_EX_NOACTIVATE as isize))
            & !(WS_EX_APPWINDOW as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex);
        SetWindowPos(
            hwnd,
            (-1isize) as HWND, // HWND_TOPMOST
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        let corner = DWMWCP_ROUND as u32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corner as *const u32) as _,
            size_of::<u32>() as u32,
        );
        let dark_val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark_val as *const i32) as _,
            size_of::<i32>() as u32,
        );
        let border = if dark {
            colorref(0x38, 0x3B, 0x46)
        } else {
            colorref(0xDC, 0xE2, 0xEC)
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            (&border as *const u32) as _,
            size_of::<u32>() as u32,
        );
    }
}

/// Poll whether Escape was pressed or a mouse button is down outside `hwnd_raw`.
pub fn is_escape_or_outside_click(hwnd_raw: isize) -> (bool, bool) {
    unsafe {
        let esc = (GetAsyncKeyState(VK_ESCAPE as i32) as u16 & 0x8000) != 0;
        let btn_down = ((GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0)
            || ((GetAsyncKeyState(VK_RBUTTON as i32) as u16 & 0x8000) != 0);
        if esc {
            return (true, btn_down);
        }
        if !btn_down {
            return (false, false);
        }
        let hwnd = hwnd_raw as HWND;
        if hwnd.is_null() || IsWindow(hwnd) == 0 {
            return (true, true);
        }
        let mut pt = POINT { x: 0, y: 0 };
        let mut rc: RECT = std::mem::zeroed();
        GetCursorPos(&mut pt);
        GetWindowRect(hwnd, &mut rc);
        let inside = pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom;
        (!inside, true)
    }
}

/// Remove the tray icon and stop the tray helper thread cleanly before app exit.
pub fn shutdown() {
    if let Some(lock) = MENU_TX.get()
        && let Ok(mut guard) = lock.lock()
    {
        *guard = None;
    }
    let tray_hwnd = TRAY_HWND.swap(0, Ordering::SeqCst) as HWND;
    if !tray_hwnd.is_null() {
        unsafe {
            remove_tray_icon(tray_hwnd);
            PostMessageW(tray_hwnd, WM_APP_SHUTDOWN, 0, 0);
        }
    }
}

/// Start the native Windows system tray thread for `main_hwnd`.
pub fn start(main_hwnd: isize, close_to_tray: bool, menu_tx: Sender<(f32, f32)>) {
    if main_hwnd == 0 {
        return;
    }
    MAIN_HWND.store(main_hwnd, Ordering::SeqCst);
    CLOSE_TO_TRAY.store(close_to_tray, Ordering::SeqCst);
    ALLOW_QUIT.store(false, Ordering::SeqCst);
    let slot = MENU_TX.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(menu_tx);
    }

    if TRAY_HWND.load(Ordering::SeqCst) != 0 {
        return;
    }

    std::thread::Builder::new()
        .name("codeshift-tray".into())
        .spawn(move || unsafe {
            run_tray_loop();
        })
        .ok();
}

/// Compute logical top-left coordinates `(x, y)` for the GPUI popup right above the cursor,
/// clamped neatly inside the monitor's work area.
unsafe fn compute_popup_logical_origin() -> (f32, f32) {
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);

        let hdc = GetDC(null_mut());
        let dpi = if !hdc.is_null() {
            let d = GetDeviceCaps(hdc, LOGPIXELSY as i32);
            ReleaseDC(null_mut(), hdc);
            if d > 0 { d as f32 } else { 96.0 }
        } else {
            96.0
        };
        let scale = dpi / 96.0;
        let w_phys = POPUP_WIDTH * scale;
        let h_phys = POPUP_HEIGHT * scale;
        let margin = 8.0 * scale;

        let mut x = pt.x as f32 - w_phys * 0.5;
        let mut y = pt.y as f32 - h_phys - margin;

        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if !monitor.is_null() {
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut mi) != 0 {
                let work = mi.rcWork;
                let max_x = work.right as f32 - w_phys - margin;
                let min_x = work.left as f32 + margin;
                x = x.clamp(min_x, max_x.max(min_x));
                if y < work.top as f32 + margin {
                    y = pt.y as f32 + margin;
                }
                let max_y = work.bottom as f32 - h_phys - margin;
                let min_y = work.top as f32 + margin;
                y = y.clamp(min_y, max_y.max(min_y));
            }
        }
        ((x / scale).round(), (y / scale).round())
    }
}

fn build_nid(hwnd: HWND, icon: isize) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_CALLBACK;
    nid.hIcon = icon as _;
    let tip = to_wide("CodeShift");
    let copy_len = tip.len().min(nid.szTip.len());
    nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
    nid
}

unsafe fn add_tray_icon(hwnd: HWND) {
    let icon = TRAY_ICON.load(Ordering::SeqCst);
    let nid = build_nid(hwnd, icon);
    unsafe {
        Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let taskbar_msg = TASKBAR_CREATED_MSG.load(Ordering::Relaxed);
        if taskbar_msg != 0 && msg == taskbar_msg {
            add_tray_icon(hwnd);
            return 0;
        }

        match msg {
            WM_TRAY_CALLBACK => {
                let event = (lparam as u32) & 0xFFFF;
                match event {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => show_main_window(),
                    WM_RBUTTONUP => {
                        let pos = compute_popup_logical_origin();
                        if let Some(lock) = MENU_TX.get()
                            && let Ok(guard) = lock.lock()
                            && let Some(tx) = guard.as_ref()
                        {
                            let _ = tx.send(pos);
                        }
                    }
                    _ => {}
                }
                0
            }
            WM_APP_SHOW_MAIN => {
                show_main_window();
                0
            }
            WM_APP_SHUTDOWN => {
                remove_tray_icon(hwnd);
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                remove_tray_icon(hwnd);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

unsafe fn run_tray_loop() {
    unsafe {
        let hinstance = GetModuleHandleW(null());
        let tray_class = to_wide(TRAY_CLASS);
        let taskbar = to_wide("TaskbarCreated");
        TASKBAR_CREATED_MSG.store(RegisterWindowMessageW(taskbar.as_ptr()), Ordering::Relaxed);

        let wc_tray = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(tray_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: tray_class.as_ptr(),
        };
        RegisterClassW(&wc_tray);

        let hwnd = CreateWindowExW(
            0,
            tray_class.as_ptr(),
            tray_class.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );
        if hwnd.is_null() {
            return;
        }

        // Load embedded resource icon #1 (`assets/app.rc`), falling back to default app icon.
        let mut owned_icon = false;
        let mut icon = LoadImageW(
            hinstance,
            1usize as *const u16,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE,
        );
        if !icon.is_null() {
            owned_icon = true;
        } else {
            icon = LoadIconW(null_mut(), IDI_APPLICATION) as _;
        }
        TRAY_ICON.store(icon as isize, Ordering::SeqCst);
        TRAY_HWND.store(hwnd as isize, Ordering::SeqCst);
        add_tray_icon(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        TRAY_HWND.store(0, Ordering::SeqCst);
        let old_icon = TRAY_ICON.swap(0, Ordering::SeqCst);
        if owned_icon && old_icon != 0 {
            DestroyIcon(old_icon as _);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_policy_respects_quit_override() {
        ALLOW_QUIT.store(false, Ordering::SeqCst);
        set_close_to_tray(true);
        assert!(!should_allow_close());

        set_close_to_tray(false);
        assert!(should_allow_close());

        set_close_to_tray(true);
        ALLOW_QUIT.store(true, Ordering::SeqCst);
        assert!(should_allow_close());
        ALLOW_QUIT.store(false, Ordering::SeqCst);
    }
}
