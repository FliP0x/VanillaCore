//! Where advancements stand on their tab: every branch as close to the one above it as it fits, and parents in the middle
//! of their children.

use rustc_hash::FxHashMap;

/// The uppermost and lowermost place at each depth of a branch, counted from its root.
type Edge = Vec<(f32, f32)>;

type Kids<'a> = &'a dyn Fn(u16) -> Vec<(u16, bool)>;

/// The children that are seen; those of an invisible one take its place.
fn seen(kids: Kids, n: u16, out: &mut Vec<u16>) {
    for (k, shown) in kids(n) {
        if shown { out.push(k) } else { seen(kids, k, out) }
    }
}

/// Lays out a branch around zero. Children come out relative to their parent.
fn branch(kids: Kids, n: u16, at: &mut FxHashMap<u16, f32>, tree: &mut FxHashMap<u16, Vec<u16>>) -> Edge {
    let mut own = Vec::new();
    seen(kids, n, &mut own);
    let mut all: Edge = Vec::new();
    let mut places = Vec::new();
    for k in &own {
        let e = branch(kids, *k, at, tree);
        let by = all.iter().zip(&e).map(|(a, b)| a.1 - b.0 + 1.0).fold(f32::MIN, f32::max);
        let by = if all.is_empty() { 0.0 } else { by };
        for (d, (a, b)) in e.into_iter().enumerate() {
            match all.get_mut(d) {
                Some(x) => *x = (x.0.min(a + by), x.1.max(b + by)),
                None => all.push((a + by, b + by)),
            }
        }
        places.push(by);
    }
    let middle = places.first().zip(places.last()).map_or(0.0, |(a, b)| (a + b) / 2.0);
    own.iter().zip(places).for_each(|(k, p)| _ = at.insert(*k, p - middle));
    tree.insert(n, own);
    std::iter::once((0.0, 0.0)).chain(all.into_iter().map(|(a, b)| (a - middle, b - middle))).collect()
}

/// Gives everything on a tab its place, across and down.
pub fn lay(kids: Kids, root: u16, places: &mut FxHashMap<u16, (f32, f32)>) {
    let (mut at, mut tree) = (FxHashMap::default(), FxHashMap::default());
    let top = branch(kids, root, &mut at, &mut tree).iter().map(|e| e.0).fold(0.0, f32::min);
    let mut todo = vec![(root, 0.0, -top)];
    while let Some((n, x, y)) = todo.pop() {
        places.insert(n, (x, y));
        todo.extend(tree.get(&n).into_iter().flatten().map(|k| (*k, x + 1.0, y + at[k])));
    }
}

#[test]
fn places() {
    // 0 has 1, 2 and 3; 1 has 4 and 5; 3 has 6, which is invisible and has 7.
    let kids = |n: u16| match n {
        0 => vec![(1, true), (2, true), (3, true)],
        1 => vec![(4, true), (5, true)],
        3 => vec![(6, false)],
        6 => vec![(7, true)],
        _ => vec![],
    };
    let mut p = FxHashMap::default();
    lay(&kids, 0, &mut p);
    assert_eq!(p[&0].0, 0.0);
    assert_eq!((p[&4], p[&5]), ((2.0, 0.0), (2.0, 1.0)));
    assert_eq!(p[&1], (1.0, 0.5));
    assert_eq!((p[&3].1 - p[&2].1, p[&7]), (1.0, (2.0, p[&3].1)));
    assert!(!p.contains_key(&6) && p.values().all(|v| v.1 >= 0.0));
}
