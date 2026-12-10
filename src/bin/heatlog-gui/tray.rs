//! heatlog in the notification area: an icon with Open, Start/Stop
//! recording and Quit, for when the window is closed or minimised to the
//! tray. Sampling and auto-record live on the worker thread, so they carry
//! on with the window gone; the menu talks to the worker directly.
//!
//! The icon is the same one heat alerts use (id 1), so an alert from the
//! tray comes from the icon already there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;

use eframe::egui;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow,
    ShowWindow, TrackPopupMenu, MF_SEPARATOR, MF_STRING, SW_HIDE, SW_RESTORE, SW_SHOW,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_LBUTTONUP,
    WM_RBUTTONUP,
};

use crate::worker::Cmd;

const CALLBACK: u32 = WM_APP + 7;
const OPEN: usize = 1;
const RECORD: usize = 2;
const QUIT: usize = 3;

/// Set while heatlog is recording, so the menu offers Stop.
pub static RECORDING: AtomicBool = AtomicBool::new(false);
/// Set by Quit: the close that follows really closes.
pub static QUITTING: AtomicBool = AtomicBool::new(false);
/// Whether the window is hidden in the tray right now.
pub static HIDDEN: AtomicBool = AtomicBool::new(false);

struct Link {
    cmds: Sender<Cmd>,
    ctx: egui::Context,
}
static LINK: Mutex<Option<Link>> = Mutex::new(None);

/// Puts the icon in the notification area and starts listening to it.
pub fn install(hwnd: isize, cmds: Sender<Cmd>, ctx: egui::Context) {
    *LINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Link { cmds, ctx });
    icon(hwnd, true);
    // SAFETY: subclassing our own window with a procedure that lives for
    // the whole program.
    unsafe {
        let _ = SetWindowSubclass(HWND(hwnd as _), Some(proc), 1, 0);
    }
}

/// Adds (or updates) the icon with its click handler, or removes it.
pub fn icon(hwnd: isize, show: bool) {
    use windows::core::PCWSTR;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{LoadIconW, IDI_APPLICATION};
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(hwnd as _),
        uID: 1,
        uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
        uCallbackMessage: CALLBACK,
        ..Default::default()
    };
    for (slot, c) in data.szTip.iter_mut().zip("heatlog".encode_utf16()) {
        *slot = c;
    }
    // SAFETY: plain Win32 calls on a struct that lives through them.
    unsafe {
        if !show {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            return;
        }
        let module = GetModuleHandleW(None).ok().map(|m| m.into());
        // The app icon is resource 1 (see build.rs).
        data.hIcon = LoadIconW(module, PCWSTR(1 as _))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default();
        if !Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() {
            let _ = Shell_NotifyIconW(NIM_ADD, &data);
        }
    }
}

/// Hides the window; the icon stays.
pub fn hide(hwnd: isize) {
    HIDDEN.store(true, Ordering::SeqCst);
    // SAFETY: showing or hiding our own window.
    unsafe {
        let _ = ShowWindow(HWND(hwnd as _), SW_HIDE);
    }
}

/// Brings the window back from the tray.
pub fn open(hwnd: isize) {
    HIDDEN.store(false, Ordering::SeqCst);
    let hwnd = HWND(hwnd as _);
    // SAFETY: as above.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = SetForegroundWindow(hwnd);
    }
    if let Some(link) = LINK.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        link.ctx.request_repaint();
    }
}

/// The message a second heatlog sends to ask the running one to show.
fn show_message() -> u32 {
    // SAFETY: registering a fixed, NUL-terminated name.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(windows::core::w!(
            "heatlog.show"
        ))
    }
}

/// Listens for a second heatlog, tray mode or not. An elevated heatlog
/// lets the message through from a normal one, which Windows otherwise
/// blocks.
pub fn listen_for_second_start(hwnd: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{ChangeWindowMessageFilterEx, MSGFLT_ALLOW};
    // SAFETY: our own window, and a procedure that lives for the whole
    // program.
    unsafe {
        let _ = ChangeWindowMessageFilterEx(HWND(hwnd as _), show_message(), MSGFLT_ALLOW, None);
        let _ = SetWindowSubclass(HWND(hwnd as _), Some(show_proc), 2, 0);
    }
}

/// From a second heatlog: asks the running one to show itself. Broadcast,
/// because it may be hidden in the tray, where it has no window to find.
pub fn show_running() {
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, ASFW_ANY, HWND_BROADCAST,
    };
    // SAFETY: plain Win32 calls with no pointers.
    unsafe {
        // The user just started this one, so it may hand over the focus.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let _ = PostMessageW(Some(HWND_BROADCAST), show_message(), WPARAM(0), LPARAM(0));
    }
}

unsafe extern "system" fn show_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == show_message() {
        open(hwnd.0 as isize);
        return LRESULT(0);
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

fn send(cmd: Cmd) {
    if let Some(link) = LINK.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = link.cmds.send(cmd);
        link.ctx.request_repaint();
    }
}

unsafe extern "system" fn proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == CALLBACK {
        match lparam.0 as u32 {
            WM_LBUTTONUP => open(hwnd.0 as isize),
            WM_RBUTTONUP | WM_CONTEXTMENU => menu(hwnd),
            _ => {}
        }
        return LRESULT(0);
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn menu(hwnd: HWND) {
    use windows::core::PCWSTR;
    let record = match RECORDING.load(Ordering::SeqCst) {
        true => "Stop recording",
        false => "Start recording",
    };
    let (open_text, record_text, quit_text) = (wide("Open heatlog"), wide(record), wide("Quit"));
    // SAFETY: a menu this function creates, shows and destroys; the
    // strings outlive the calls that read them.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let _ = AppendMenuW(menu, MF_STRING, OPEN, PCWSTR(open_text.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, RECORD, PCWSTR(record_text.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, QUIT, PCWSTR(quit_text.as_ptr()));
        let mut at = Default::default();
        let _ = GetCursorPos(&mut at);
        // Without this the menu does not close when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            at.x,
            at.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        match chosen.0 as usize {
            OPEN => open(hwnd.0 as isize),
            RECORD => send(match RECORDING.load(Ordering::SeqCst) {
                true => Cmd::Stop,
                false => Cmd::Record,
            }),
            QUIT => {
                QUITTING.store(true, Ordering::SeqCst);
                // eframe closes on its next frame, and a hidden window
                // draws none: show it for that moment.
                open(hwnd.0 as isize);
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            _ => {}
        }
    }
}
