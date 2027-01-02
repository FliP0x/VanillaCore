//! Tells where the program was when Windows ends it for a forbidden memory access or something like it.
//!
//! That is no panic. Without this, the server would be gone without a word.

/// Has to run before anything else.
#[cfg(windows)]
pub fn watch() {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[repr(C)]
    struct Record {
        code: u32,
        flags: u32,
        next: *const Record,
        at: usize,
        count: u32,
        more: [usize; 15],
    }
    #[repr(C)]
    struct Pointers {
        record: *const Record,
        context: *const c_void,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetUnhandledExceptionFilter(f: unsafe extern "system" fn(*const Pointers) -> i32) -> *const c_void;
        fn GetModuleHandleW(name: *const u16) -> usize;
        fn GetCurrentProcessorNumber() -> u32;
    }
    const STACK_OVERFLOW: u32 = 0xC000_00FD;
    const ACCESS: u32 = 0xC000_0005;
    const GO_ON: i32 = 0;
    static BROKEN: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn told(p: *const Pointers) -> i32 {
        // The first one is the cause, whatever breaks after it.
        if BROKEN.swap(true, Ordering::SeqCst) {
            return GO_ON;
        }
        // SAFETY: Windows gives valid pointers, and the calls only read.
        let (r, base, core) = unsafe { (&*(*p).record, GetModuleHandleW(std::ptr::null()), GetCurrentProcessorNumber()) };
        let what = match r.more[0] {
            _ if r.code != ACCESS => String::new(),
            0 => format!(", reading {:#x}", r.more[1]),
            1 => format!(", writing {:#x}", r.more[1]),
            _ => format!(", running {:#x}", r.more[1]),
        };
        let thread = std::thread::current();
        vs_world::warning!("BROKEN by Windows in thread {}: error {:#010x} at program + {:#x}{what}, on processor {core}", thread.name().unwrap_or("?"), r.code, r.at.wrapping_sub(base));
        vs_world::log::finish();
        if r.code != STACK_OVERFLOW {
            vs_world::warning!("it came from\n{}", std::backtrace::Backtrace::force_capture());
            vs_world::log::finish();
            crate::desk::broke();
        }
        GO_ON
    }

    // Telling may get stuck, as anything can be broken by then. A server that hangs is worse than one that is gone.
    _ = std::thread::Builder::new().name("fault".into()).spawn(|| {
        while !BROKEN.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(1));
        }
        std::thread::sleep(Duration::from_secs(15));
        std::process::abort();
    });
    // SAFETY: the function has the form Windows asks for and stays for as long as the program.
    unsafe { SetUnhandledExceptionFilter(told) };
}

#[cfg(not(windows))]
pub fn watch() {}

/// Breaks the program on purpose, to see what the log tells.
pub fn test() {
    // SAFETY: none. It is meant to end the program.
    unsafe { std::ptr::write_volatile(std::hint::black_box(16 as *mut u8), 1) };
}
