//! Numbers of 26.3 and what they are in 26.4.1, for worlds that were saved by it. Written by tools/gen_moved.py.

use crate::State;

/// Old number, new number, how many in a row.
type Runs = &'static [(u16, u16, u16)];

#[rustfmt::skip]
const STATES: Runs = &[
    (0, 0, 8599), (8599, 9010, 34), (8633, 9045, 1), (8634, 9047, 6128), (14762, 15587, 2064), (16826, 17655, 9934), (26760, 27601, 3758), (30518, 32594, 621),
    (31139, 33216, 2427), (33566, 35683, 2157),
];

#[rustfmt::skip]
const ITEMS: Runs = &[
    (0, 0, 12), (12, 24, 401), (413, 429, 94), (507, 524, 91), (598, 620, 189), (787, 810, 346), (1133, 1157, 193), (1326, 1351, 142),
    (1468, 1494, 103), (1571, 1599, 87),
];

#[rustfmt::skip]
const COMPONENTS: Runs = &[
    (0, 0, 45), (45, 46, 77),
];

fn find(runs: Runs, old: i32) -> Option<u16> {
    let old = u16::try_from(old).ok()?;
    let (from, to, n) = runs[..runs.partition_point(|r| r.0 <= old)].last()?;
    (old - from < *n).then(|| to + (old - from))
}

pub fn state(old: i32) -> Option<State> {
    find(STATES, old).map(State)
}

pub fn item(old: i32) -> Option<u16> {
    find(ITEMS, old)
}

pub fn component(old: i32) -> Option<u8> {
    find(COMPONENTS, old).map(|c| c as u8)
}
