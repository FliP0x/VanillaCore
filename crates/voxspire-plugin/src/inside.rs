//! What plugins see.

use crate::*;
use std::alloc::{GlobalAlloc, Layout};

/// Memory is only handed out, never taken back: the server puts everything back after each call.
struct Up;
static mut NEXT: usize = 0;

unsafe impl GlobalAlloc for Up {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        use core::arch::wasm32::{memory_grow, memory_size};
        unsafe extern "C" {
            static __heap_base: u8;
        }
        // SAFETY: plugins have a single thread, and everything behind `__heap_base` belongs to this.
        unsafe {
            if NEXT == 0 {
                NEXT = &raw const __heap_base as usize;
            }
            let at = (NEXT + l.align() - 1) & !(l.align() - 1);
            let end = at + l.size();
            let have = memory_size(0) * 65536;
            if end > have && memory_grow(0, (end - have).div_ceil(65536)) == usize::MAX {
                return std::ptr::null_mut();
            }
            NEXT = end;
            at as *mut u8
        }
    }
    unsafe fn dealloc(&self, _: *mut u8, _: Layout) {}
}

#[global_allocator]
static MEMORY: Up = Up;

#[link(wasm_import_module = "voxspire")]
unsafe extern "C" {
    /// Asks something and gives the length of the answer.
    fn ask(at: *const u8, len: usize) -> usize;
    /// Fetches the answer.
    fn answer(to: *mut u8);
    /// Why the plugin ends now.
    fn broke(at: *const u8, len: usize);
}

fn say<T: Wire>(a: Ask) -> T {
    let q = a.packed();
    // SAFETY: the server reads and writes just what it is told.
    let data = unsafe {
        let mut data = vec![0; ask(q.as_ptr(), q.len())];
        answer(data.as_mut_ptr());
        data
    };
    T::unpacked(&data).expect("the server answers what was asked")
}

pub trait Plugin {
    fn about() -> About;
    /// A command of this plugin. The text is shown to whoever typed it.
    fn command(_: &Command) -> Result<String, String> {
        Err("This plugin has no commands".into())
    }
    /// Something happened. For questions, an error refuses it and says why, and some of `Event` may be changed.
    fn event(_: On, _: &mut Event) -> Result<(), String> {
        Ok(())
    }
}

/// Data that is kept.
#[derive(Clone, Copy)]
pub struct Data(u8, u128);

/// The data of the whole server.
pub fn server() -> Data {
    Data(0, 0)
}

impl Data {
    fn owner(self) -> Owner {
        if self.0 == 0 { Owner::Server } else { Owner::Player(self.1) }
    }
    pub fn get<T: Wire>(self, name: &str) -> Option<T> {
        say::<Option<Vec<u8>>>(Ask::Get(self.owner(), name.into())).and_then(|d| T::unpacked(&d))
    }
    pub fn set<T: Wire>(self, name: &str, v: &T) {
        say(Ask::Set(self.owner(), name.into(), Some(v.packed())))
    }
    pub fn forget(self, name: &str) {
        say(Ask::Set(self.owner(), name.into(), None))
    }
    /// All names that begin like this, in order.
    pub fn names(self, begin: &str) -> Vec<String> {
        say(Ask::Names(self.owner(), begin.into()))
    }
}

impl Player {
    pub fn data(&self) -> Data {
        Data(1, self.id)
    }
    pub fn spot(&self) -> Spot {
        say(Ask::Spot(self.id))
    }
    pub fn held(&self) -> Option<Item> {
        say(Ask::Held(self.id))
    }
    /// Takes so many of what this player holds, if there are that many.
    pub fn take_held(&self, count: i32) -> Option<Item> {
        say(Ask::TakeHeld(self.id, count))
    }
    /// Gives all of it, or nothing if there is no room.
    pub fn give(&self, i: &Item) -> bool {
        say(Ask::Give(self.id, i.data.clone()))
    }
    pub fn tell(&self, text: &str) {
        say(Ask::Tell(self.id, text.into()))
    }
    /// Takes the player somewhere. The server decides how long to stand still before.
    pub fn send(&self, to: &Spot, name: &str) {
        say(Ask::Send(self.id, to.clone(), name.into(), false))
    }
    /// Takes the player somewhere without waiting.
    pub fn put(&self, to: &Spot) {
        say(Ask::Send(self.id, to.clone(), String::new(), true))
    }
    /// A line above the hotbar.
    pub fn hint(&self, text: &str) {
        say(Ask::Hint(self.id, text.into()))
    }
    /// How many of an item this player carries.
    pub fn count(&self, item: &str) -> i32 {
        say(Ask::Count(self.id, item.into()))
    }
    /// Takes so many of an item, or none if there are not enough.
    pub fn take(&self, item: &str, count: i32) -> bool {
        say(Ask::Take(self.id, item.into(), count))
    }
    /// Shows a menu.
    pub fn show(&self, m: &Menu) {
        say(Ask::Menu(self.id, m.clone()))
    }
    /// Closes whatever screen is open.
    pub fn close(&self) {
        say(Ask::Close(self.id))
    }
    /// Says something to a mod of this player.
    pub fn packet(&self, channel: &str, data: &[u8]) {
        say(Ask::Packet(self.id, channel.into(), data.to_vec()))
    }
    /// Calls `On::Timer` with this player and name, unless the server ends before.
    pub fn after(&self, ticks: i32, name: &str) {
        say(Ask::After(ticks, Some(self.id), name.into()))
    }
}

pub fn online() -> Vec<Player> {
    say(Ask::Online)
}

/// Some of an item, written like in `/give`: `diamond`, or `stone[custom_name="Next page"]`.
pub fn item(what: &str, count: i32) -> Item {
    say(Ask::Make(what.into(), count))
}

/// Has the server do a command, once this call is over and only if it ends well.
pub fn run(command: &str) {
    say(Ask::Run(command.into()))
}

/// Calls `On::Timer` with this name, unless the server ends before.
pub fn after(ticks: i32, name: &str) {
    say(Ask::After(ticks, None, name.into()))
}

pub fn announce(text: &str) {
    say(Ask::Announce(text.into()))
}

/// Nothing if it is not loaded, or too far from what the plugin was called for.
pub fn block_at(world: &str, x: i32, y: i32, z: i32) -> Option<String> {
    say(Ask::BlockAt(world.into(), x, y, z))
}

/// A command that everybody may use.
pub fn command(line: &str, help: &str) -> Usage {
    Usage { line: line.into(), help: help.into(), everybody: true }
}

/// A command for operators.
pub fn operators(line: &str, help: &str) -> Usage {
    Usage { line: line.into(), help: help.into(), everybody: false }
}

// ---- what the server calls ----

#[doc(hidden)]
pub fn hand_over(data: Vec<u8>) -> u64 {
    let (at, len) = (data.as_ptr() as u64, data.len() as u64);
    std::mem::forget(data);
    at << 32 | len
}

#[doc(hidden)]
pub fn call<P: Plugin>(at: *const u8, len: usize) -> u64 {
    // SAFETY: the server has written its message there.
    let data = unsafe { std::slice::from_raw_parts(at, len) };
    let r = match Call::unpacked(data).expect("a message of the server") {
        Call::Command(c) => P::command(&c).map(|text| Answer { text, event: None }),
        Call::Event(mut e) => {
            let before = e.clone();
            P::event(On::ALL[e.on as usize], &mut e).map(|()| Answer { text: String::new(), event: (e != before).then_some(e) })
        }
    };
    hand_over(r.packed())
}

#[doc(hidden)]
pub fn watch() {
    std::panic::set_hook(Box::new(|p| {
        let t = p.to_string();
        // SAFETY: as above.
        unsafe { broke(t.as_ptr(), t.len()) }
    }));
}

/// Makes a plugin of a type.
#[macro_export]
macro_rules! plugin {
    ($p:ty) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn voxspire_version() -> i32 {
            $crate::VERSION
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn voxspire_room(len: usize) -> *mut u8 {
            let mut v = std::mem::ManuallyDrop::new(Vec::<u8>::with_capacity(len));
            v.as_mut_ptr()
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn voxspire_about() -> u64 {
            $crate::hand_over($crate::wire::Wire::packed(&<$p as $crate::Plugin>::about()))
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn voxspire_call(at: *const u8, len: usize) -> u64 {
            $crate::watch();
            $crate::call::<$p>(at, len)
        }
    };
}
