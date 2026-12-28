//! Bringing back an earlier state of the world, while the server does not run.

use std::io::Write;
use std::path::{Path, PathBuf};
use vs_world::save::backup::{Shelf, now, size, when};
use vs_world::save::store::Store;

/// Shows the backups and asks for one, unless its number is given. The world of today is only renamed.
pub fn run(from: &Path, world: &Path, id: Option<u32>) -> Result<(), Box<dyn std::error::Error>> {
    if !from.is_dir() {
        return Err(format!("there are no backups in {}", from.display()).into());
    }
    let mut shelf = Shelf::open(from)?;
    if shelf.backups.is_empty() {
        return Err(format!("there are no backups in {}", from.display()).into());
    }
    let id = match id {
        Some(n) => n,
        None => {
            println!("Backups of {}, {} together:\n", world.display(), size(shelf.size()));
            for b in &shelf.backups {
                println!("{:>5}   {}   {}, {} chunks changed", b.id, when(b.time), b.why, b.chunks);
            }
            print!("\nWhich one should come back? Type its number, or nothing to leave everything as it is: ");
            std::io::stdout().flush()?;
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            if line.trim().is_empty() {
                println!("Nothing was changed.");
                return Ok(());
            }
            line.trim().parse().map_err(|_| "that is not a number, so nothing was changed")?
        }
    };
    let time = shelf.backups.iter().find(|b| b.id == id).map(|b| b.time).ok_or(format!("there is no backup {id}, so nothing was changed"))?;
    if world.exists() {
        // Fails while a server uses the world.
        drop(Store::new(world)?);
    }
    let beside = |what: &str| -> PathBuf {
        let stamp = when(now()).replace(':', "-").replace(' ', "_");
        let name = format!("{}_{what}_{stamp}", world.file_name().unwrap_or_default().to_string_lossy());
        (1..).map(|n| world.with_file_name(if n == 1 { name.clone() } else { format!("{name}_{n}") })).find(|p| !p.exists()).unwrap_or_default()
    };
    let new = beside("restoring");
    println!("Getting the world of {} back ...", when(time));
    let (chunks, broken) = shelf.restore(id, &new)?;
    for b in &broken {
        println!("DAMAGED, and left out: {b}");
    }
    if !new.join("level.dat").exists() {
        return Err(format!("the backup has no level.dat, so nothing was changed. What could be read is in {}", new.display()).into());
    }
    if world.exists() {
        let old = beside("before");
        std::fs::rename(world, &old)?;
        println!("The world as it was until now is in {}", old.display());
    }
    std::fs::rename(&new, world)?;
    println!("Done: {chunks} chunks{}. Start the server as usual.", if broken.is_empty() { ", all complete".into() } else { format!(", {} things were damaged", broken.len()) });
    Ok(())
}
