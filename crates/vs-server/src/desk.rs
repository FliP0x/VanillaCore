//! The console the server was started from: how it goes away once the window is there, and what closing it does.
//!
//! A start file says with `VOXSPIRE_WINDOW`, which is its own path, that it can do without its console. Then the server
//! starts a copy of itself that has none, and goes as soon as the window of the copy is open. If there is no window, the
//! server simply runs in the console.

use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the system, or somebody at the console, wants the server to stop.
static STOP: AtomicBool = AtomicBool::new(false);
/// Whether Windows ends the program in a few seconds.
#[cfg(windows)]
static HURRY: AtomicBool = AtomicBool::new(false);
/// Whether everything is saved.
static DONE: AtomicBool = AtomicBool::new(false);
/// How the first program ends when its copy has a window. Start files then close the console.
#[cfg(windows)]
const MOVED: u8 = 76;

pub fn stops() -> bool {
    STOP.load(Ordering::Acquire)
}

pub fn done() {
    DONE.store(true, Ordering::Relaxed);
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::io::{BufRead, IsTerminal, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, ExitCode, Stdio};
    use std::time::Duration;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(f: unsafe extern "system" fn(u32) -> i32, add: i32) -> i32;
        fn SetStdHandle(which: u32, to: usize) -> i32;
    }
    const DETACHED: u32 = 8;
    const NO_WINDOW: u32 = 0x0800_0000;
    const COPY: &str = "VOXSPIRE_COPY";
    const FROM: &str = "VOXSPIRE_WINDOW";
    const OPEN: &str = "\u{1}open";
    const NONE: &str = "\u{1}none";

    /// Windows calls this on a thread of its own when somebody presses Ctrl+C, closes the console or logs off.
    unsafe extern "system" fn asked(what: u32) -> i32 {
        HURRY.fetch_or(what >= 2, Ordering::Relaxed);
        let again = STOP.swap(true, Ordering::AcqRel);
        if what < 2 {
            // Whoever presses it twice means it.
            return !again as i32;
        }
        // The program ends as soon as this returns, or after a few seconds.
        while !DONE.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        1
    }

    pub fn watch() {
        // SAFETY: the function has the form Windows asks for and stays for as long as the program.
        unsafe { SetConsoleCtrlHandler(asked, 1) };
    }

    pub fn hurry() -> bool {
        HURRY.load(Ordering::Relaxed) || vs_window::ends()
    }

    /// Whether this is the copy without a console.
    pub fn alone() -> bool {
        std::env::var_os(COPY).is_some()
    }

    /// Lets a copy take over. Returns how this program should end, or nothing if it has to run the server itself.
    pub fn hand_over() -> Option<ExitCode> {
        const HERE: [&str; 5] = ["nogui", "-nogui", "--nogui", "--version", "--restore"];
        if alone() || std::env::var_os(FROM).is_none() || !std::io::stdout().is_terminal() || std::env::args().any(|a| HERE.contains(&a.as_str())) {
            return None;
        }
        let mut c = Command::new(std::env::current_exe().ok()?);
        c.args(std::env::args_os().skip(1)).env(COPY, "1").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(DETACHED);
        let mut copy = c.spawn().ok()?;
        for l in std::io::BufReader::new(copy.stdout.take()?).lines().map_while(Result::ok) {
            match l.as_str() {
                OPEN => return Some(ExitCode::from(MOVED)),
                NONE => {
                    _ = copy.wait();
                    return None;
                }
                // It may have to say why it cannot even get that far.
                l => println!("{l}"),
            }
        }
        let code = copy.wait().ok()?.code().unwrap_or(1);
        Some(ExitCode::from(code.clamp(0, 255) as u8))
    }

    /// Tells the first program whether the window is open. Nobody reads what is written after that.
    pub fn window(open: bool) {
        if !alone() {
            return;
        }
        let mut out = std::io::stdout().lock();
        _ = writeln!(out, "{}", if open { OPEN } else { NONE }).and_then(|_| out.flush());
        if open {
            // SAFETY: Rust writes to nowhere when there is no such handle.
            unsafe {
                SetStdHandle(-11i32 as u32, 0);
                SetStdHandle(-12i32 as u32, 0);
            }
        }
    }

    /// Runs the start file once more, a moment after this program has ended.
    pub fn again() {
        let Some(file) = std::env::var_os(FROM).filter(|_| alone()) else { return };
        let mut line = std::ffi::OsString::from("/d /s /c \"ping -n 2 127.0.0.1 >nul & call \"");
        line.push(file);
        line.push("\"");
        for a in std::env::args_os().skip(1) {
            line.push(" \"");
            line.push(a);
            line.push("\"");
        }
        line.push("\"");
        let mut c = Command::new("cmd");
        c.raw_arg(line).env_remove(COPY).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(NO_WINDOW);
        if let Err(e) = c.spawn() {
            vs_world::warning!("cannot start again: {e}");
        }
    }

    /// The program is about to be ended by Windows, and its window with it. Opens a console that says so.
    pub fn broke() {
        if alone() {
            let mut c = Command::new("cmd");
            c.raw_arg("/d /c start \"Voxspire server\" cmd /d /k \"echo The server stopped because of an error. The end of logs\\latest.log says what happened.\"");
            _ = c.creation_flags(NO_WINDOW).spawn();
        }
    }
}

#[cfg(not(windows))]
mod system {
    use super::*;

    unsafe extern "C" {
        fn signal(which: i32, f: extern "C" fn(i32)) -> usize;
    }

    extern "C" fn asked(which: i32) {
        STOP.store(true, Ordering::Relaxed);
        // The second time ends it at once.
        // SAFETY: allowed in here.
        unsafe { signal(which, std::mem::transmute::<usize, extern "C" fn(i32)>(0)) };
    }

    pub fn watch() {
        // Closed terminal, Ctrl+C, and how services are stopped.
        for s in [1, 2, 15] {
            // SAFETY: the function only sets a flag.
            unsafe { signal(s, asked) };
        }
    }

    pub fn hurry() -> bool {
        false
    }

    pub fn alone() -> bool {
        false
    }

    pub fn hand_over() -> Option<std::process::ExitCode> {
        None
    }

    pub fn window(_: bool) {}

    pub fn again() {}
}

pub use system::*;
