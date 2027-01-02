//! The window of the server: how it is doing, who is there, and its console.
//!
//! It has a thread of its own and only shows what is told to it. It draws when something has changed, at most thirty times
//! a second, and not at all while nobody can see it.

pub mod load;
pub mod pages;
pub mod paint;
#[cfg(windows)]
mod tray;
pub mod view;

use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use pages::{Act, Field, Focus};
pub use pages::{Answer, People, Person, Row, Value};
pub use view::{Glance, Guest, Kind, State};
use view::View;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Icon, Theme, Window as Real, WindowId};

/// What is told to the window.
enum Word {
    Line(Kind, String),
    Glance(Glance),
    State(State),
    Address(String),
    People(People),
    Rows(Vec<Row>),
    Answer(Answer),
    /// What a line may go on with.
    Hints(String, Vec<String>),
    /// From the icon next to the clock.
    #[cfg(windows)]
    Show,
    #[cfg(windows)]
    Halt,
    End,
}

/// What the window wants from the server.
pub enum Order {
    /// A command.
    Line(String),
    /// Asks how a line may go on.
    Complete(String),
}

#[derive(Default)]
struct Mail {
    words: Mutex<Vec<Word>>,
    /// Whether the window knows that there is something.
    rung: AtomicBool,
}

/// Belongs to the server. The window goes with it.
pub struct Window {
    mail: Arc<Mail>,
    bell: EventLoopProxy<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Writes lines into the console of the window.
#[derive(Clone)]
pub struct Pen(Arc<Mail>, EventLoopProxy<()>);

impl Pen {
    fn tell(&self, w: Word) {
        self.0.words.lock().unwrap_or_else(|e| e.into_inner()).push(w);
        if !self.0.rung.swap(true, Relaxed) {
            _ = self.1.send_event(());
        }
    }

    pub fn line(&self, kind: Kind, text: String) {
        self.tell(Word::Line(kind, text));
    }
}

impl Window {
    /// Opens the window, or says why that is not possible, for instance on a computer without a screen. What is typed goes to `typed`.
    pub fn open(version: String, typed: mpsc::Sender<Order>, hidden: bool) -> Result<Self, String> {
        let (to, ready) = mpsc::channel();
        let mail = Arc::new(Mail::default());
        let m = mail.clone();
        let thread = std::thread::Builder::new().name("window".into()).spawn(move || {
            // A window that breaks must not harm the server; the console keeps working.
            _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| show(version, typed, m, &to, hidden)));
        });
        let thread = thread.map_err(|e| e.to_string())?;
        let bell = ready.recv().unwrap_or(Err("it broke".into()))?;
        Ok(Self { mail, bell, thread: Some(thread) })
    }

    pub fn pen(&self) -> Pen {
        Pen(self.mail.clone(), self.bell.clone())
    }

    pub fn glance(&self, g: Glance) {
        self.pen().tell(Word::Glance(g));
    }

    pub fn state(&self, s: State) {
        self.pen().tell(Word::State(s));
    }

    pub fn address(&self, a: String) {
        self.pen().tell(Word::Address(a));
    }

    pub fn people(&self, p: People) {
        self.pen().tell(Word::People(p));
    }

    pub fn rows(&self, r: Vec<Row>) {
        self.pen().tell(Word::Rows(r));
    }

    pub fn answer(&self, a: Answer) {
        self.pen().tell(Word::Answer(a));
    }

    pub fn hints(&self, line: String, words: Vec<String>) {
        self.pen().tell(Word::Hints(line, words));
    }

    /// Leaves the window open until somebody closes it, so that they can read what went wrong.
    pub fn wait(mut self) {
        self.state(State::Broken);
        self.thread.take().map(|t| t.join());
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if let Some(t) = self.thread.take() {
            self.pen().tell(Word::End);
            _ = t.join();
        }
    }
}

/// Whether the server has saved everything.
static OVER: AtomicBool = AtomicBool::new(false);

/// Whether Windows is about to shut down or log off.
static ENDS: AtomicBool = AtomicBool::new(false);

pub fn ends() -> bool {
    ENDS.load(Relaxed)
}

/// Everything is saved, so Windows may end the program.
pub fn over() {
    OVER.store(true, Relaxed);
}

/// Windows tells windows that it is about to shut down, and ends their programs a moment later. winit does not pass that on.
#[cfg(windows)]
mod farewell {
    use super::*;
    use std::sync::OnceLock;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowLongPtrW(window: isize, what: i32, to: isize) -> isize;
        fn ShutdownBlockReasonCreate(window: isize, why: *const u16) -> i32;
        fn CallWindowProcW(f: isize, window: isize, message: u32, a: usize, b: isize) -> isize;
    }
    const PROCEDURE: i32 = -4;
    const END_SESSION: u32 = 0x16;
    static BEFORE: OnceLock<isize> = OnceLock::new();
    static TYPED: Mutex<Option<mpsc::Sender<Order>>> = Mutex::new(None);

    unsafe extern "system" fn heard(window: isize, message: u32, a: usize, b: isize) -> isize {
        if message == END_SESSION && a != 0 {
            ENDS.store(true, Relaxed);
            // Without a reason Windows ends the program after five seconds.
            let why: Vec<u16> = "Saving the world".encode_utf16().chain([0]).collect();
            // SAFETY: the window is ours, and the text ends with a zero.
            unsafe { ShutdownBlockReasonCreate(window, why.as_ptr()) };
            if let Some(t) = &*TYPED.lock().unwrap_or_else(|e| e.into_inner()) {
                _ = t.send(Order::Line("stop".into()));
            }
            while !OVER.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if tray::heard(window, message, b) {
            return 0;
        }
        // SAFETY: what the window would have done by itself.
        unsafe { CallWindowProcW(BEFORE.get().copied().unwrap_or(0), window, message, a, b) }
    }

    pub fn watch(w: &Real, typed: mpsc::Sender<Order>) {
        let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) else { return };
        *TYPED.lock().unwrap_or_else(|e| e.into_inner()) = Some(typed);
        // The procedure of winit is known before anything can reach ours, as this thread also gets the messages.
        // SAFETY: the window is ours, and the function has the form Windows asks for.
        let old = unsafe { SetWindowLongPtrW(h.hwnd.get(), PROCEDURE, heard as *const () as isize) };
        _ = BEFORE.set(old);
    }
}

fn show(version: String, typed: mpsc::Sender<Order>, mail: Arc<Mail>, ready: &mpsc::Sender<Result<EventLoopProxy<()>, String>>, hidden: bool) {
    let Some(fonts) = paint::Fonts::find() else {
        _ = ready.send(Err("no font was found".into()));
        return;
    };
    let mut b = EventLoop::with_user_event();
    #[cfg(windows)]
    winit::platform::windows::EventLoopBuilderExtWindows::with_any_thread(&mut b, true);
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        winit::platform::x11::EventLoopBuilderExtX11::with_any_thread(&mut b, true);
        winit::platform::wayland::EventLoopBuilderExtWayland::with_any_thread(&mut b, true);
    }
    let events: EventLoop<()> = match b.build() {
        Ok(e) => e,
        Err(e) => {
            _ = ready.send(Err(e.to_string()));
            return;
        }
    };
    let mut app = App {
        view: View::new(version),
        fonts,
        typed,
        mail,
        ready: Some(ready.clone()),
        bell: events.create_proxy(),
        hidden,
        window: None,
        #[cfg(windows)]
        tray: None,
        told: false,
        shown: !hidden,
        meter: load::Meter::default(),
        keys: ModifiersState::empty(),
        drags: false,
        stale: true,
        drawn: Instant::now(),
        measured: None,
        seen: true,
        clipboard: None,
        ends: false,
    };
    if let Err(e) = events.run_app(&mut app)
        && let Some(r) = app.ready.take()
    {
        _ = r.send(Err(e.to_string()));
    }
}

type Surface = softbuffer::Surface<Rc<Real>, Rc<Real>>;

struct App {
    view: View,
    fonts: paint::Fonts,
    typed: mpsc::Sender<Order>,
    mail: Arc<Mail>,
    ready: Option<mpsc::Sender<Result<EventLoopProxy<()>, String>>>,
    bell: EventLoopProxy<()>,
    hidden: bool,
    window: Option<(Rc<Real>, Surface)>,
    #[cfg(windows)]
    tray: Option<tray::Icon>,
    /// Whether somebody was told where the window went.
    told: bool,
    /// Whether the window is there, be it minimised or not.
    shown: bool,
    meter: load::Meter,
    keys: ModifiersState,
    drags: bool,
    /// Whether something has changed since it was drawn.
    stale: bool,
    drawn: Instant,
    measured: Option<Instant>,
    /// Whether anybody can see the window.
    seen: bool,
    clipboard: Option<arboard::Clipboard>,
    ends: bool,
}

const FRAME: Duration = Duration::from_millis(33);
const SECOND: Duration = Duration::from_secs(1);

impl App {
    fn open(&mut self, on: &ActiveEventLoop) -> Result<(), String> {
        let icon = Icon::from_rgba(include_bytes!("logo.rgba").to_vec(), 64, 64).ok();
        let look = Real::default_attributes().with_title("Voxspire server").with_theme(Some(Theme::Dark)).with_window_icon(icon).with_visible(!self.hidden);
        let look = look.with_inner_size(LogicalSize::new(1000.0, 660.0)).with_min_inner_size(LogicalSize::new(880.0, 520.0));
        let w = Rc::new(on.create_window(look).map_err(|e| e.to_string())?);
        let c = softbuffer::Context::new(w.clone()).map_err(|e| e.to_string())?;
        let s = Surface::new(&c, w.clone()).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        farewell::watch(&w, self.typed.clone());
        #[cfg(windows)]
        {
            self.tray = tray::Icon::new(&w, Pen(self.mail.clone(), self.bell.clone()));
        }
        self.window = Some((w, s));
        Ok(())
    }

    fn draw(&mut self) {
        let Some((w, surface)) = &mut self.window else { return };
        let size = w.inner_size();
        let (Some(x), Some(y)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        if surface.resize(x, y).is_err() {
            return;
        }
        let Ok(mut dots) = surface.buffer_mut() else { return };
        self.view.draw(&mut paint::Canvas::new(&mut dots, size.width as usize, size.height as usize), &mut self.fonts, w.scale_factor() as f32);
        _ = dots.present();
        (self.stale, self.drawn) = (false, Instant::now());
    }

    fn read(&mut self, on: &ActiveEventLoop) {
        self.mail.rung.store(false, Relaxed);
        let words = std::mem::take(&mut *self.mail.words.lock().unwrap_or_else(|e| e.into_inner()));
        for w in words {
            self.stale = true;
            match w {
                Word::Line(k, t) => self.view.say(k, &t),
                Word::Glance(g) => {
                    #[cfg(windows)]
                    if let Some(t) = &self.tray {
                        let n = g.players.len();
                        t.tip(format!("Voxspire server: {} player{}, {:.1} ms per tick", n, if n == 1 { "" } else { "s" }, g.tick));
                    }
                    self.view.glance(g);
                }
                Word::State(s) => {
                    self.view.state = s;
                    if s == State::Broken {
                        // Somebody has to see what went wrong.
                        self.show();
                    }
                }
                Word::People(p) => self.view.hear_people(p),
                Word::Rows(r) => self.view.rows = r,
                Word::Answer(a) => self.view.answer = Some(a),
                Word::Hints(l, w) => self.view.hear_hints(&l, w),
                #[cfg(windows)]
                Word::Show => self.show(),
                #[cfg(windows)]
                Word::Halt => {
                    if let Some(a) = self.view.stop() {
                        self.act(a);
                    } else if self.view.question.is_some() {
                        self.show();
                    }
                }
                Word::Address(a) => self.view.address = a,
                Word::End => {
                    self.ends = true;
                    #[cfg(windows)]
                    {
                        self.tray = None;
                    }
                    on.exit();
                }
            }
        }
    }

    fn show(&mut self) {
        let Some((w, _)) = self.window.as_ref().filter(|_| !self.hidden) else { return };
        w.set_visible(true);
        w.set_minimized(false);
        w.focus_window();
        (self.shown, self.seen, self.stale) = (true, true, true);
    }

    /// Whether the window can go away without anybody losing it.
    fn hides(&self) -> bool {
        #[cfg(windows)]
        return self.tray.is_some() && self.view.setting("window_hides") == Some(Value::Switch(true));
        #[cfg(not(windows))]
        false
    }

    fn hide(&mut self) {
        if let Some((w, _)) = &self.window {
            w.set_visible(false);
        }
        (self.shown, self.seen) = (false, false);
        #[cfg(windows)]
        if let Some(t) = self.tray.as_ref().filter(|_| !self.told && !self.hidden) {
            t.balloon("The server keeps running", "Click this icon to get the window back. A right click can stop the server.");
        }
        self.told = true;
    }

    fn act(&mut self, a: Act) {
        self.stale = true;
        match a {
            Act::Run(l) => _ = self.typed.send(Order::Line(l)),
            Act::Complete(l) => _ = self.typed.send(Order::Complete(l)),
            Act::Stop => _ = self.typed.send(Order::Line("stop".into())),
            Act::Copy(t) => {
                if self.clipboard().is_some_and(|c| c.set_text(t.clone()).is_ok()) {
                    self.view.copied = Some(t);
                }
            }
        }
    }

    fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut()
    }

    fn copy(&mut self) {
        if let Some(t) = self.view.marked_text()
            && let Some(c) = self.clipboard()
        {
            _ = c.set_text(t);
        }
    }

    fn paste(&mut self) {
        let text = self.clipboard().and_then(|c| c.get_text().ok());
        self.view.hints.clear();
        if let (Some(t), Some(f)) = (text, self.view.field()) {
            f.insert(&t);
        }
    }

    /// Closing the window hides it, or stops the server as in Mojang's. With players there it asks first.
    fn close(&mut self, on: &ActiveEventLoop) {
        if self.view.state == State::Broken {
            on.exit();
        } else if self.hides() && self.view.state != State::Saving {
            self.hide();
        } else if let Some(a) = self.view.stop() {
            self.act(a);
        }
        self.stale = true;
    }

    fn key(&mut self, key: &Key, text: Option<&str>) {
        let ctrl = self.keys.control_key() || self.keys.super_key();
        let shift = self.keys.shift_key();
        let v = &mut self.view;
        self.stale = true;
        let console = v.focus == Focus::Console;
        let act = match key {
            // The key right of the space bar counts as both, and writes letters on many keyboards.
            Key::Character(c) if ctrl && !self.keys.alt_key() => {
                match c.to_lowercase().as_str() {
                    "c" => self.copy(),
                    "v" => self.paste(),
                    _ => {}
                }
                return;
            }
            Key::Named(NamedKey::Tab) => v.tab(shift),
            Key::Named(NamedKey::Enter) => v.confirm(),
            Key::Named(NamedKey::Escape) => {
                v.escape();
                None
            }
            Key::Named(NamedKey::ArrowUp) if console => {
                v.earlier(true);
                None
            }
            Key::Named(NamedKey::ArrowDown) if console => {
                v.earlier(false);
                None
            }
            Key::Named(NamedKey::PageUp) => {
                v.scroll(v.page());
                None
            }
            Key::Named(NamedKey::PageDown) => {
                v.scroll(-v.page());
                None
            }
            // Other keys alone change nothing.
            Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::AltGraph) => return,
            _ => {
                v.hints.clear();
                if matches!(key, Key::Named(NamedKey::End)) && console {
                    v.up = 0;
                }
                if let Some(f) = v.field() {
                    write(f, key, text.unwrap_or_default());
                }
                None
            }
        };
        if let Some(a) = act {
            self.act(a);
        }
    }
}

fn write(f: &mut Field, key: &Key, text: &str) {
    match key {
        Key::Named(NamedKey::Backspace) => f.delete(true),
        Key::Named(NamedKey::Delete) => f.delete(false),
        Key::Named(NamedKey::ArrowLeft) => f.step(false),
        Key::Named(NamedKey::ArrowRight) => f.step(true),
        Key::Named(NamedKey::Home) => f.cursor = 0,
        Key::Named(NamedKey::End) => f.cursor = f.text.len(),
        _ => f.insert(text),
    }
}

impl ApplicationHandler<()> for App {
    fn resumed(&mut self, on: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let r = self.open(on);
        if r.is_err() {
            on.exit();
        }
        if let Some(to) = self.ready.take() {
            _ = to.send(r.map(|_| self.bell.clone()));
        }
    }

    fn user_event(&mut self, on: &ActiveEventLoop, _: ()) {
        self.read(on);
    }

    fn window_event(&mut self, on: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        match e {
            WindowEvent::RedrawRequested => return self.draw(),
            WindowEvent::CloseRequested => self.close(on),
            WindowEvent::Occluded(o) => self.seen = !o && (self.shown || self.hidden),
            WindowEvent::Resized(s) => self.seen = s.width > 0 && s.height > 0 && (self.shown || self.hidden),
            WindowEvent::ScaleFactorChanged { .. } => {}
            WindowEvent::Focused(f) => self.view.focused = f,
            WindowEvent::ModifiersChanged(m) => {
                self.keys = m.state();
                return;
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => self.key(&event.logical_key, event.text.as_deref()),
            WindowEvent::MouseWheel { delta, .. } => {
                let n = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 3.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 18.0,
                };
                self.view.scroll(n.round() as i32);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.view.mouse = (position.x as f32, position.y as f32);
                if self.drags
                    && let (Some(m), Some(s)) = (self.view.marked, self.view.spot())
                {
                    self.view.marked = Some((m.0, s));
                }
                if let Some((w, _)) = &self.window {
                    let over = self.view.deed().is_some_and(|d| !matches!(d, pages::Deed::Rest | pages::Deed::Shut));
                    w.set_cursor(if over { CursorIcon::Pointer } else { CursorIcon::Default });
                }
            }
            // In tests the real mouse is always somewhere else.
            WindowEvent::CursorLeft { .. } if self.hidden => return,
            WindowEvent::CursorLeft { .. } => self.view.mouse = (-1.0, -1.0),
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.drags = state == ElementState::Pressed && self.view.over_console();
                if state == ElementState::Pressed {
                    if let Some(a) = self.view.click() {
                        self.act(a);
                    }
                    self.view.marked = self.view.spot().filter(|_| self.drags).map(|s| (s, s));
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => {
                if matches!(self.view.deed(), Some(pages::Deed::Menu(_) | pages::Deed::Shut)) {
                    _ = self.view.click();
                    self.stale = true;
                    return;
                }
                if self.view.marked_text().is_some() { self.copy() } else { self.paste() }
            }
            _ => return,
        }
        self.stale = true;
    }

    fn about_to_wait(&mut self, on: &ActiveEventLoop) {
        if self.ends {
            return;
        }
        // A number may still wait when the window goes away.
        while let Some(a) = self.view.due(Instant::now()) {
            self.act(a);
        }
        if !self.seen {
            if let Some(p) = self.view.pending.first() {
                return on.set_control_flow(ControlFlow::WaitUntil(p.2));
            }
            // What is said meanwhile rings the bell.
            return on.set_control_flow(ControlFlow::Wait);
        }
        let now = Instant::now();
        if self.measured.is_none_or(|t| now - t >= SECOND) {
            (self.view.load, self.measured, self.stale) = (self.meter.read(), Some(now), true);
        }
        let mut next = self.measured.unwrap_or(now) + SECOND;
        if self.stale {
            if self.hidden {
                // Windows does not ask to draw what nobody can see.
                self.draw();
            } else if now - self.drawn >= FRAME {
                if let Some((w, _)) = &self.window {
                    w.request_redraw();
                }
            } else {
                next = self.drawn + FRAME;
            }
        }
        if let Some(p) = self.view.pending.first() {
            next = next.min(p.2);
        }
        on.set_control_flow(ControlFlow::WaitUntil(next));
    }
}
