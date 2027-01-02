//! Every condition of Mojang's advancements must be one that this server can check.

use std::path::Path;

#[test]
fn all_understood() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1");
    if !root.join("gamedata/advancements.bin").exists() {
        eprintln!("no recording; skipped");
        return;
    }
    vs_world::load(&root).unwrap();
    let (all, criteria, odd) = vs_world::advance::review();
    assert_eq!((all, criteria), (127, 411));
    assert!(odd.is_empty(), "{odd:#?}");
}
