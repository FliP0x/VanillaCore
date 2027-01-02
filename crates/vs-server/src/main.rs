//! The Voxspire server program.

mod conn;
mod desk;
mod fault;
mod login;
mod mojang;
mod paper;
mod restore;

use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};
use conn::Door;
use vs_sched::pool::Pool;
use vs_window::{Answer, Glance, Guest, Kind, Order, People, Person, Row, State, Value, Window};
use vs_world::accounts::Gate;
use vs_world::game::{Config, Game};

/// The heap of Windows took up to a fifth of a tick.
#[cfg(feature = "fast-heap")]
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Tells start.bat to start the program again.
const AGAIN: u8 = 75;

const TICK: Duration = Duration::from_millis(50);

/// Which commit this program was made from.
const VERSION: &str = concat!("Voxspire ", env!("CARGO_PKG_VERSION"), " for Minecraft 26.4.1, version ", env!("VOXSPIRE_COMMIT"));

fn main() -> std::process::ExitCode {
    if let Some(code) = desk::hand_over() {
        return code;
    }
    let start = Instant::now();
    desk::watch();
    std::panic::set_hook(Box::new(|p| {
        let thread = std::thread::current();
        vs_world::warning!("BROKEN in thread {}: {p}\n{}", thread.name().unwrap_or("?"), std::backtrace::Backtrace::force_capture());
    }));
    fault::watch();
    let mut code = 0;
    // A panic has told about itself already.
    let mut window = None;
    let ok = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut window))) {
        Ok(Ok(again)) => {
            if again {
                code = AGAIN;
            }
            true
        }
        Ok(Err(e)) => {
            vs_world::warning!("The server cannot run: {e}");
            false
        }
        Err(_) => false,
    };
    let n = vs_world::log::warnings();
    vs_world::note!("{} after {}, {n} warning{}", if ok { "Ended" } else { "BROKE DOWN" }, vs_world::log::span(start.elapsed()), if n == 1 { "" } else { "s" });
    vs_world::log::finish();
    desk::done();
    vs_window::over();
    if let Some(w) = window.filter(|_| !ok) {
        // The reason stands in it.
        w.wait();
    }
    if ok && code == AGAIN {
        desk::again();
    }
    if ok { std::process::ExitCode::from(code) } else { std::process::ExitCode::FAILURE }
}

/// Returns whether the program should be started again.
fn run(window: &mut Option<Window>) -> Result<bool, Box<dyn std::error::Error>> {
    let start = Instant::now();
    let mut address: Option<String> = None;
    let mut root = PathBuf::from("reference/26.4.1");
    let mut ticks = u64::MAX;
    let mut folder = Some(PathBuf::from("world"));
    let mut seed = None;
    let mut flat = false;
    let mut door: Option<String> = None;
    let mut sessions = mojang::LIST.to_owned();
    let mut accounts_file = PathBuf::from("accounts.json");
    let mut settings_file = PathBuf::from("settings.json");
    let mut crash = false;
    let mut fault = false;
    let mut logs = Some(PathBuf::from("logs"));
    let mut backups: Option<PathBuf> = None;
    let mut plugins: Option<PathBuf> = None;
    let mut keeps = true;
    let mut restore: Option<String> = None;
    // A person gets the window, but not a service or a test, of which nobody sees the console either.
    let mut gui = std::io::stdout().is_terminal() || desk::alone();
    let mut hidden = false;
    let mut args = std::env::args().skip(1).peekable();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--listen" => address = Some(value()?),
            "--data" => root = value()?.into(),
            "--ticks" => ticks = value()?.parse()?,
            "--world" => folder = Some(value()?.into()),
            "--log-folder" => logs = Some(value()?.into()),
            "--no-log" => logs = None,
            "--backups" => backups = Some(value()?.into()),
            "--no-backups" => keeps = false,
            "--plugins" => plugins = Some(value()?.into()),
            // With a number, or it shows a list and asks.
            "--restore" => restore = Some(args.next_if(|n| n.parse::<u32>().is_ok()).unwrap_or_default()),
            // To see whether the log tells enough about a crash.
            // The first is how Mojang's server spells it.
            "nogui" | "-nogui" | "--nogui" => gui = false,
            "--gui" => gui = true,
            "--test-window" => (gui, hidden) = (true, true),
            "--test-crash" => crash = true,
            "--test-fault" => fault = true,
            "--version" => {
                println!("{VERSION}");
                return Ok(false);
            }
            "--no-save" => folder = None,
            "--seed" => seed = Some(value()?.parse()?),
            "--login" => door = Some(value()?),
            // How it was written before there were Mojang accounts.
            "--accounts" => door = Some(if value()?.parse()? { "invite" } else { "none" }.into()),
            // For tests: another place that says who somebody is.
            "--session-server" => sessions = value()?,
            "--accounts-file" => accounts_file = value()?.into(),
            "--settings-file" => settings_file = value()?.into(),
            "--flat" => flat = value()?.parse()?,
            _ => return Err(format!("unknown option {a}; known: --listen, --data, --ticks, --world, --no-save, --seed, --flat, --login, --accounts-file, --settings-file, --log-folder, --no-log, --backups, --no-backups, --plugins, --restore, --nogui, --gui, --version, --test-crash, --test-fault, --test-window").into()),
        }
    }
    let settings = vs_world::settings::Settings::load(&settings_file)?;
    // Beside the world, unless told otherwise, in a folder for each world.
    let backups = folder.as_ref().filter(|_| keeps).map(|w| {
        let base = backups.or_else(|| settings.backup_folder.as_ref().map(PathBuf::from)).unwrap_or_else(|| w.parent().unwrap_or(w).join("backups"));
        base.join(w.file_name().unwrap_or(std::ffi::OsStr::new("world")))
    });
    if let Some(n) = restore {
        let (Some(b), Some(w)) = (backups, folder) else { return Err("there is no world to restore".into()) };
        if let Err(e) = restore::run(&b, &w, n.parse().ok()) {
            println!("Not restored: {e}");
            std::process::exit(1);
        }
        return Ok(false);
    }
    let log = logs.map(|l| vs_world::log::open(&l)).transpose()?;
    vs_world::say!("{VERSION}");
    if let Some(l) = &log {
        vs_world::say!("writing down what happens in {}", l.display());
    }
    vs_world::note!("program {}, {} {}", std::env::current_exe().unwrap_or_default().display(), std::env::consts::OS, std::env::consts::ARCH);
    let (type_in, console) = std::sync::mpsc::channel();
    if gui {
        match Window::open(concat!("Minecraft 26.4.1, version ", env!("CARGO_PKG_VERSION")).into(), type_in.clone(), hidden) {
            Ok(w) => {
                let pen = w.pen();
                vs_world::log::tap(Box::new(move |to, l| pen.line(if to == vs_world::log::To::Warning { Kind::Warning } else { Kind::Said }, l.to_owned())));
                *window = Some(w);
                desk::window(true);
            }
            Err(_) if desk::alone() => {
                desk::window(false);
                return Ok(false);
            }
            Err(e) => vs_world::say!("no window, as {e}"),
        }
    }
    let cpu = vs_sched::cpu::Cpu::detect();
    // Before any other thread starts, so that all keep to it.
    let plan = cpu.limit(settings.cores as usize);
    vs_world::say!("processor: {}, {} cores, {} threads", cpu.name, cpu.cores.len(), cpu.threads());
    vs_world::say!("using {} of {} cores{}", plan.cores, cpu.cores.len(), if plan.cores < cpu.cores.len() { " (see \"cores\" in the settings)" } else { "" });
    vs_data::files::open(&root);
    // Beside the world as well. Without a world there are none, unless they are asked for.
    let plugins = plugins.or_else(|| Some(folder.as_ref()?.parent()?.join("plugins")));
    vs_world::packs::lay(&root, vs_world::packs::find(folder.as_deref(), plugins.as_deref()));
    vs_world::load(&root)?;
    let members = Arc::new(vs_world::members::Members::open(accounts_file.with_file_name("players.json"), &accounts_file)?);
    let mut statics = conn::Statics::load(&root.join("gamedata"), members.clone())?;
    if let Some(p) = &plugins {
        paper::ready(p);
    }
    let config = Config { settings, plugins, backups, settings_file: Some(settings_file), max_players: 100, online: false, flat, seed: seed.unwrap_or_else(random_seed), folder };
    match &config.folder {
        Some(f) => vs_world::say!("world folder: {}{}", f.display(), if f.join("level.dat").exists() { "" } else { " (new)" }),
        None => vs_world::say!("this world will not be saved"),
    }
    let mut s = config.settings.clone();
    vs_world::note!("settings: {}", vs_world::settings::ITEMS.iter().map(|i| format!("{} = {}", i.key, s.get(i))).collect::<Vec<_>>().join(", "));
    let online = Arc::new(AtomicUsize::new(0));
    let (to_game, inputs) = std::sync::mpsc::sync_channel(16 * 1024);

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(plan.threads.clamp(1, 4)).enable_all().build()?;
    let door = door.unwrap_or_else(|| "mojang".into());
    // Without any check nobody else should get in, unless somebody asks for just that.
    let address = address.unwrap_or_else(|| if door == "none" { "127.0.0.1:25565" } else { "0.0.0.0:25565" }.into());
    let listener = runtime.block_on(tokio::net::TcpListener::bind(&address)).map_err(|e| match e.kind() {
        std::io::ErrorKind::AddrInUse => format!("another server already runs at {address}. If its window is hidden, look for its icon next to the clock"),
        _ => format!("cannot listen on {address}: {e}"),
    })?;
    let open = !listener.local_addr()?.ip().is_loopback();
    let mut gate: Option<Arc<dyn Gate>> = None;
    let mut who_is: Option<vs_world::accounts::WhoIs> = None;
    match door.as_str() {
        "mojang" => {
            let s = Arc::new(mojang::Sessions::new(&sessions));
            statics.door = Door::Mojang(s.clone());
            who_is = Some(Arc::new(move |n: &str| s.account(n)));
            gate = Some(members.clone());
            let who = if config.settings.whitelist { "players on the whitelist may join; type invite <name> to add somebody" } else { "anybody with a Mojang account may join, as the whitelist is off" };
            vs_world::say!("{who}");
            if sessions != mojang::LIST {
                vs_world::say!("WARNING: {sessions} says who somebody is, not Mojang");
            }
        }
        "invite" => {
            let mut a = vs_world::accounts::Accounts::open(accounts_file)?;
            a.public = login::public_of(&a.secret);
            let a = Arc::new(a);
            statics.door = Door::Invited(a.clone());
            gate = Some(a);
            vs_world::say!("players need an invite; type invite <name> to make one");
        }
        "none" if open => vs_world::say!("WARNING: anybody who reaches this computer can join under any name and is an operator"),
        "none" => vs_world::say!("nobody checks who joins, so only this computer can"),
        d => return Err(format!("--login {d} is unknown; it can be mojang, invite or none").into()),
    }
    let statics = Arc::new(statics);
    vs_world::say!("listening on {}", listener.local_addr()?);
    if let Some(w) = window {
        w.address(reach(listener.local_addr()?));
    }
    runtime.spawn(conn::accept(listener, statics.clone(), to_game, online.clone(), config.max_players));
    read_console(type_in);

    let mut game = Game::new(&root, config, Arc::new(Pool::new(plan.workers, plan.background)), plan.background, statics.recipes.clone())?;
    vs_data::files::close();
    // Whoever knocks meanwhile waits: nobody comes in before the plugins are there.
    game.start_plugins();
    vs_world::say!("ready after {:.1} s; type stop to save and quit", start.elapsed().as_secs_f32());
    members.meet(game.known_people());
    game.accounts = gate;
    game.who_is = who_is;
    game.told = window.is_some().then(Vec::new);
    let mut shown = (people(&game), rows(&game));
    if let Some(w) = window {
        w.rows(shown.1.clone());
        w.people(shown.0.clone());
    }
    let mut next = Instant::now();
    let mut counted = (Instant::now(), 0);
    for _ in 0..ticks {
        inputs.try_iter().for_each(|i| game.handle(i));
        let mut stop = false;
        let mut ran = false;
        for order in console.try_iter() {
            let line = match order {
                Order::Line(l) => l,
                Order::Complete(l) => {
                    if let Some(w) = window {
                        let mut all = vs_world::syntax::complete(&game.world, &l);
                        if vs_world::syntax::asks_plugins(&l, true) {
                            all = game.plugin_words(None, &l);
                        }
                        w.hints(l.clone(), all);
                    }
                    continue;
                }
            };
            ran = true;
            let line = line.trim().trim_start_matches('/');
            match line {
                "" => {}
                "stop" => stop = true,
                _ => game.console(line),
            }
        }
        if stop || desk::stops() || game.restarts {
            break;
        }
        let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            game.tick();
            if crash {
                panic!("crashed on purpose, because of --test-crash");
            }
        }));
        if fault {
            fault::test();
        }
        if went.is_err() {
            // Most of the world is still whole, so nobody should lose what they have done since it was last saved.
            vs_world::warning!("saving what can be saved");
            _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| game.stop(true)));
            drop(game);
            return Err("the game broke, see above".into());
        }
        online.store(game.player_count(), std::sync::atomic::Ordering::Relaxed);
        let now = Instant::now();
        let length = game.pace.length();
        counted.1 += 1;
        let took = (now - counted.0).as_secs_f32();
        if let Some(w) = window.as_ref().filter(|_| took >= 1.0) {
            w.glance(glance(&game, counted.1, took));
            counted = (now, 0);
        }
        let told = game.told.as_mut().map(std::mem::take).unwrap_or_default();
        if let Some(w) = window {
            // The window shows what it asked for at once, and what others change within a second.
            if ran || !told.is_empty() || counted.1 == 0 {
                let new = (people(&game), rows(&game));
                if ran || new.0 != shown.0 {
                    w.people(new.0.clone());
                }
                if ran || new.1 != shown.1 {
                    w.rows(new.1.clone());
                }
                shown = new;
            }
            told.into_iter().for_each(|t| w.answer(Answer { text: t.text, refused: t.refused, copy: t.copy }));
        }
        next = if game.pace.sprints() { now } else { next + length };
        // A sprint would fill the queue of every player within moments. Whoever is stuck only slows it down to normal speed.
        while (game.pace.sprints() || length < TICK) && now.elapsed() < TICK && game.outruns_players() {
            std::thread::sleep(Duration::from_millis(1));
        }
        match next.checked_duration_since(now) {
            Some(d) => std::thread::sleep(d),
            // Like Vanilla, catch up on short delays but forget long ones.
            None if now - next > Duration::from_secs(2) => {
                vs_world::warning!("the world was {:.1} s behind and skips that time", (now - next).as_secs_f32());
                next = now;
            }
            None => {}
        }
    }
    let again = game.restarts;
    if let Some(w) = window {
        w.state(State::Saving);
    }
    vs_world::say!("saving the world");
    game.stop(!desk::hurry());
    drop(game);
    vs_world::say!("{}", if again { "stopped, to start again" } else { "stopped" });
    Ok(again)
}

/// Where players find the server, for the window.
fn reach(at: std::net::SocketAddr) -> String {
    let port = if at.port() == 25565 { String::new() } else { format!(":{}", at.port()) };
    if at.ip().is_loopback() {
        return format!("Join at localhost{port}, only from this computer");
    }
    // Finds out which address this computer would use. Nothing is sent.
    let home = || {
        let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        s.connect("192.0.2.1:9").ok()?;
        Some(s.local_addr().ok()?.ip())
    };
    match home().filter(|_| at.ip().is_unspecified()) {
        Some(ip) => format!("Join at localhost{port}, or at home {ip}{port}"),
        None if at.ip().is_unspecified() => format!("Join at localhost{port}"),
        None => format!("Join at {at}"),
    }
}

/// Lines typed into the console.
fn read_console(to: std::sync::mpsc::Sender<Order>) {
    std::thread::spawn(move || {
        for l in std::io::stdin().lines().map_while(Result::ok) {
            if to.send(Order::Line(l)).is_err() {
                break;
            }
        }
    });
}

/// What the window shows of the last `ticks` ticks, which took `secs` seconds.
fn glance(game: &Game, ticks: usize, secs: f32) -> Glance {
    let last = || game.times.iter().rev().take(ticks.max(1));
    let (s, spawn) = (game.sight(), game.spawn_point());
    Glance {
        tick: last().sum::<f32>() / last().count().max(1) as f32,
        worst: last().copied().fold(0.0, f32::max),
        per_second: ticks as f32 / secs,
        wanted: 1.0 / game.pace.length().as_secs_f32(),
        players: s.players.into_iter().map(|(name, place, ping)| Guest { operator: s.operators.contains(&name), name, place: place.into(), ping }).collect(),
        places: game.places(),
        spawn: [spawn.x, spawn.y, spawn.z],
        entities: s.entities,
        chunks: s.chunks,
    }
}

/// Who may join, for the window.
fn people(game: &Game) -> People {
    let r = game.accounts.as_ref().map(|a| a.roster());
    let (open, banned) = (r.is_none(), game.banned_names());
    let r = r.unwrap_or_default();
    People { open, address: r.address, known: r.all.into_iter().map(|p| Person { name: p.name, operator: p.operator, waits: p.waits }).collect(), knocks: r.knocks.into_iter().filter(|k| !banned.iter().any(|b| b.0.eq_ignore_ascii_case(k))).collect(), banned }
}

/// The settings, for the window.
fn rows(game: &Game) -> Vec<Row> {
    use vs_world::settings::{ITEMS, Kind};
    let mut s = game.settings();
    let value = |k: &Kind, s: &mut vs_world::settings::Settings| match k {
        Kind::Switch(f) => Value::Switch(*f(s)),
        Kind::Number(f, least, most) => Value::Number(*f(s), *least, *most),
    };
    ITEMS.iter().map(|i| Row { page: i.page.into(), key: i.key.into(), label: i.label.into(), help: i.help.into(), value: value(&i.kind, &mut s) }).collect()
}

fn random_seed() -> i64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish() as i64
}
