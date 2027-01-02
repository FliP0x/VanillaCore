//! Worlds of older versions. They are changed as they are played in, so one is copied as a whole first.

use super::chunk::VERSION;
use super::store::Store;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for f in fs::read_dir(from)? {
        let f = f?;
        let new = to.join(f.file_name());
        if f.file_type()?.is_dir() {
            copy(&f.path(), &new)?;
        } else if f.file_name() != "session.lock" {
            // The lock is held by this program, and Windows lets nobody read it.
            fs::copy(f.path(), &new)?;
        }
    }
    Ok(())
}

/// Where the copy of a world is put.
fn place(world: &Path) -> PathBuf {
    let name = world.file_name().map_or("world".into(), |n| n.to_string_lossy());
    world.with_file_name(format!("{name} before 26.4.1"))
}

/// Keeps a copy of a world from an older version before anything in it is changed.
pub fn keep(world: &Path, store: &Store) -> io::Result<()> {
    let Some(level) = store.read_file("level.dat") else { return Ok(()) };
    let version = level.compound("Data").and_then(|d| d.int("DataVersion")).unwrap_or(0) as i32;
    if version > VERSION {
        return Err(io::Error::other("this world was saved by a newer version of the game, and this one would damage it"));
    }
    let to = place(world);
    if version == VERSION || to.exists() {
        return Ok(());
    }
    crate::say!("this world is from an older version of the game. Copying it to {} first", to.display());
    let part = to.with_file_name("world being copied");
    if part.exists() {
        fs::remove_dir_all(&part)?;
    }
    if let Err(e) = copy(world, &part).and_then(|()| fs::rename(&part, &to)) {
        _ = fs::remove_dir_all(&part);
        return Err(io::Error::other(format!("the world is from an older version and could not be copied first, so nothing was changed: {e}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vs_net::nbt::Compound;

    #[test]
    fn copies_once_and_refuses_newer() {
        let base = std::env::temp_dir().join(format!("vs-older-{}", std::process::id()));
        _ = fs::remove_dir_all(&base);
        let world = base.join("my.world");
        fs::create_dir_all(world.join("players")).unwrap();
        fs::write(world.join("players/a.dat"), b"one").unwrap();
        let level = |v: i32| Compound::new().with("Data", Compound::new().with("DataVersion", v));
        let store = Store::new(&world).unwrap();
        store.write_file("level.dat", level(VERSION)).unwrap();
        keep(&world, &store).unwrap();
        assert!(!place(&world).exists());
        store.write_file("level.dat", level(VERSION - 1)).unwrap();
        keep(&world, &store).unwrap();
        assert_eq!(fs::read(place(&world).join("players/a.dat")).unwrap(), b"one");
        fs::write(world.join("players/a.dat"), b"two").unwrap();
        keep(&world, &store).unwrap();
        assert_eq!(fs::read(place(&world).join("players/a.dat")).unwrap(), b"one");
        store.write_file("level.dat", level(VERSION + 1)).unwrap();
        assert!(keep(&world, &store).is_err());
        drop(store);
        fs::remove_dir_all(&base).unwrap();
    }
}
