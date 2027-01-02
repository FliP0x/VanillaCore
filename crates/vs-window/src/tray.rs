//! The icon next to the clock, for as long as the window is there. Windows only: elsewhere there may be no such place.

use super::*;
use std::sync::OnceLock;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[repr(C)]
struct Data {
    size: u32,
    window: isize,
    id: u32,
    flags: u32,
    message: u32,
    icon: isize,
    tip: [u16; 128],
    state: u32,
    mask: u32,
    info: [u16; 256],
    version: u32,
    title: [u16; 64],
    kind: u32,
    guid: [u32; 4],
    large: isize,
}

#[repr(C)]
#[derive(Default)]
struct Point(i32, i32);

#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(what: u32, data: *const Data) -> i32;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn SendMessageW(window: isize, message: u32, a: usize, b: isize) -> isize;
    fn PostMessageW(window: isize, message: u32, a: usize, b: isize) -> i32;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn CreatePopupMenu() -> isize;
    fn AppendMenuW(menu: isize, flags: u32, id: usize, text: *const u16) -> i32;
    fn TrackPopupMenu(menu: isize, flags: u32, x: i32, y: i32, zero: i32, window: isize, area: usize) -> i32;
    fn DestroyMenu(menu: isize) -> i32;
    fn GetCursorPos(p: *mut Point) -> i32;
    fn SetForegroundWindow(window: isize) -> i32;
}

const ADD: u32 = 0;
const CHANGE: u32 = 1;
const REMOVE: u32 = 2;
/// Our own message, with which the icon reports the mouse.
const CALL: u32 = 0x8000 + 77;
static PEN: OnceLock<Pen> = OnceLock::new();
/// The message that says that the bar of Windows is new and all icons are gone.
static NEW_BAR: OnceLock<u32> = OnceLock::new();
static TIP: Mutex<String> = Mutex::new(String::new());

fn wide(t: &str) -> Vec<u16> {
    t.encode_utf16().chain([0]).collect()
}

fn put<const N: usize>(to: &mut [u16; N], t: &str) {
    for (a, b) in to[..N - 1].iter_mut().zip(t.encode_utf16()) {
        *a = b;
    }
}

fn tell(window: isize, what: u32, balloon: Option<(&str, &str)>) -> bool {
    // SAFETY: winit answers with the icon it gave the window, or nothing.
    let icon = unsafe { SendMessageW(window, 0x7F, 0, 0) };
    let mut d = Data { size: size_of::<Data>() as u32, window, id: 1, flags: 1 | 2 | 4, message: CALL, icon, tip: [0; 128], state: 0, mask: 0, info: [0; 256], version: 0, title: [0; 64], kind: 0, guid: [0; 4], large: 0 };
    put(&mut d.tip, &TIP.lock().unwrap_or_else(|e| e.into_inner()));
    if let Some((title, text)) = balloon {
        d.flags |= 0x10;
        // The usual sign, without a sound.
        d.kind = 1 | 0x10;
        put(&mut d.title, title);
        put(&mut d.info, text);
    }
    // SAFETY: the data is as Windows wants it and only read during the call.
    unsafe { Shell_NotifyIconW(what, &d) != 0 }
}

pub struct Icon(isize);

impl Icon {
    pub fn new(w: &Real, pen: Pen) -> Option<Self> {
        let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) else { return None };
        _ = PEN.set(pen);
        // SAFETY: the text ends with a zero.
        NEW_BAR.get_or_init(|| unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) });
        *TIP.lock().unwrap_or_else(|e| e.into_inner()) = "Voxspire server".into();
        tell(h.hwnd.get(), ADD, None).then_some(Self(h.hwnd.get()))
    }

    /// What stands there when the mouse rests on it.
    pub fn tip(&self, t: String) {
        let mut old = TIP.lock().unwrap_or_else(|e| e.into_inner());
        if *old != t {
            *old = t;
            drop(old);
            tell(self.0, CHANGE, None);
        }
    }

    pub fn balloon(&self, title: &str, text: &str) {
        tell(self.0, CHANGE, Some((title, text)));
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        tell(self.0, REMOVE, None);
    }
}

/// Messages of the window that concern the icon. Returns whether it was one.
pub fn heard(window: isize, message: u32, b: isize) -> bool {
    let Some(pen) = PEN.get() else { return false };
    if Some(&message) == NEW_BAR.get() {
        tell(window, ADD, None);
        return false;
    }
    if message != CALL {
        return false;
    }
    match b as u32 & 0xFFFF {
        // A click, or one on what it said.
        0x202 | 0x405 => pen.tell(Word::Show),
        0x205 => match menu(window) {
            1 => pen.tell(Word::Show),
            2 => pen.tell(Word::Halt),
            _ => {}
        },
        _ => {}
    }
    true
}

fn menu(window: isize) -> i32 {
    let mut p = Point::default();
    // SAFETY: the window is ours, texts end with a zero, and the menu is gone before this returns.
    unsafe {
        let m = CreatePopupMenu();
        AppendMenuW(m, 0, 1, wide("Open").as_ptr());
        AppendMenuW(m, 0x800, 0, std::ptr::null());
        AppendMenuW(m, 0, 2, wide("Stop the server").as_ptr());
        GetCursorPos(&mut p);
        // Otherwise the menu stays when somebody clicks elsewhere.
        SetForegroundWindow(window);
        let picked = TrackPopupMenu(m, 0x100 | 0x20, p.0, p.1, 0, window, 0);
        PostMessageW(window, 0, 0, 0);
        DestroyMenu(m);
        picked
    }
}
