//! The Voxspire server program.

mod conn;
mod fault;
mod login;
mod restore;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};
use vs_sched::pool::Pool;
use vs_world::game::{Config, Game};

/// The heap of Windows took up to a fifth of a tick.
#[cfg(feature = "fast-heap")]
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Tells start.bat to start the program again.
const AGAIN: u8 = 75;

const TICK: Duration = Duration::from_millis(50);

/// Which commit this program was made from.
const VERSION: &str = concat!("Voxspire ", env!("CARGO_PKG_VERSION"), " for Minecraft 26.3, version ", env!("VOXSPIRE_COMMIT"));

fn main() -> std::process::ExitCode {
    let start = Instant::now();
    std::panic::set_hook(Box::new(|p| {
        let thread = std::thread::current();
        vs_world::warning!("BROKEN in thread {}: {p}\n{}", thread.name().unwrap_or("?"), std::backtrace::Backtrace::force_capture());
    }));
    fault::watch();
    let mut code = 0;
    // A panic has told about itself already.
    let ok = match std::panic::catch_unwind(run) {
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
    if ok { std::process::ExitCode::from(code) } else { std::process::ExitCode::FAILURE }
}

/// Returns whether the program should be started again.
fn run() -> Result<bool, Box<dyn std::error::Error>> {
    let start = Instant::now();
    let mut address = "127.0.0.1:25565".to_owned();
    let mut root = PathBuf::from("reference/26.3");
    let mut ticks = u64::MAX;
    let mut folder = Some(PathBuf::from("world"));
    let mut seed = None;
    let mut flat = false;
    let mut accounts: Option<bool> = None;
    let mut accounts_file = PathBuf::from("accounts.json");
    let mut settings_file = PathBuf::from("settings.json");
    let mut crash = false;
    let mut fault = false;
    let mut logs = Some(PathBuf::from("logs"));
    let mut backups: Option<PathBuf> = None;
    let mut keeps = true;
    let mut restore: Option<String> = None;
    let mut args = std::env::args().skip(1).peekable();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--listen" => address = value()?,
            "--data" => root = value()?.into(),
            "--ticks" => ticks = value()?.parse()?,
            "--world" => folder = Some(value()?.into()),
            "--log-folder" => logs = Some(value()?.into()),
            "--no-log" => logs = None,
            "--backups" => backups = Some(value()?.into()),
            "--no-backups" => keeps = false,
            // With a number, or it shows a list and asks.
            "--restore" => restore = Some(args.next_if(|n| n.parse::<u32>().is_ok()).unwrap_or_default()),
            // To see whether the log tells enough about a crash.
            "--test-crash" => crash = true,
            "--test-fault" => fault = true,
            "--version" => {
                println!("{VERSION}");
                return Ok(false);
            }
            "--no-save" => folder = None,
            "--seed" => seed = Some(value()?.parse()?),
            "--accounts" => accounts = Some(value()?.parse()?),
            "--accounts-file" => accounts_file = value()?.into(),
            "--settings-file" => settings_file = value()?.into(),
            "--flat" => flat = value()?.parse()?,
            _ => return Err(format!("unknown option {a}; known: --listen, --data, --ticks, --world, --no-save, --seed, --flat, --accounts, --accounts-file, --settings-file, --log-folder, --no-log, --backups, --no-backups, --restore, --version, --test-crash, --test-fault").into()),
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
    let cpu = vs_sched::cpu::Cpu::detect();
    // Before any other thread starts, so that all keep to it.
    let plan = cpu.limit(settings.cores as usize);
    vs_world::say!("processor: {}, {} cores, {} threads", cpu.name, cpu.cores.len(), cpu.threads());
    vs_world::say!("using {} of {} cores{}", plan.cores, cpu.cores.len(), if plan.cores < cpu.cores.len() { " (see \"cores\" in the settings)" } else { "" });
    vs_world::load(&root)?;
    let mut statics = conn::Statics::load(&root.join("gamedata"))?;
    let config = Config { settings, backups, settings_file: Some(settings_file), max_players: 100, online: false, flat, seed: seed.unwrap_or_else(random_seed), folder };
    match &config.folder {
        Some(f) => vs_world::say!("world folder: {}{}", f.display(), if f.join("level.dat").exists() { "" } else { " (new)" }),
        None => vs_world::say!("this world will not be saved"),
    }
    let mut s = config.settings.clone();
    vs_world::note!("settings: {}", vs_world::settings::ITEMS.iter().map(|i| format!("{} = {}", i.key, s.get(i))).collect::<Vec<_>>().join(", "));
    let online = Arc::new(AtomicUsize::new(0));
    let (to_game, inputs) = std::sync::mpsc::sync_channel(16 * 1024);

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(plan.threads.clamp(1, 4)).enable_all().build()?;
    let listener = runtime.block_on(tokio::net::TcpListener::bind(&address))?;
    // Names alone prove nothing, so whoever comes from another computer has to show a key.
    let open = !listener.local_addr()?.ip().is_loopback();
    if accounts.unwrap_or(open) {
        let mut a = vs_world::accounts::Accounts::open(accounts_file)?;
        a.public = login::public_of(&a.secret);
        statics.accounts = Some((Arc::new(a), login::Locks::new()?));
        vs_world::say!("players need an invite; type invite <name> to make one");
    } else if open {
        vs_world::say!("WARNING: anybody who reaches this computer can join under any name and is an operator");
    }
    let statics = Arc::new(statics);
    vs_world::say!("listening on {}", listener.local_addr()?);
    runtime.spawn(conn::accept(listener, statics.clone(), to_game, online.clone(), config.max_players));
    let console = console();

    let mut game = Game::new(&root, config, Arc::new(Pool::new(plan.workers, plan.background)), plan.background, statics.recipes.clone())?;
    vs_world::say!("ready after {:.1} s; type stop to save and quit", start.elapsed().as_secs_f32());
    game.accounts = statics.accounts.as_ref().map(|a| a.0.clone());
    let mut next = Instant::now();
    for _ in 0..ticks {
        inputs.try_iter().for_each(|i| game.handle(i));
        let mut stop = false;
        for line in console.try_iter() {
            let line = line.trim().trim_start_matches('/');
            match line {
                "" => {}
                "stop" => stop = true,
                _ => vs_world::command::run(&mut game, None, line),
            }
        }
        if stop || game.restarts {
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
            _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| game.stop()));
            drop(game);
            return Err("the game broke, see above".into());
        }
        online.store(game.player_count(), std::sync::atomic::Ordering::Relaxed);
        let now = Instant::now();
        next = if game.sprint > 0 { now } else { next + TICK };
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
    vs_world::say!("saving the world");
    game.stop();
    drop(game);
    vs_world::say!("{}", if again { "stopped, to start again" } else { "stopped" });
    Ok(again)
}

/// Lines typed into the console.
fn console() -> std::sync::mpsc::Receiver<String> {
    let (to, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::stdin().lines().map_while(Result::ok) {
            if to.send(l).is_err() {
                break;
            }
        }
    });
    lines
}

fn random_seed() -> i64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish() as i64
}
