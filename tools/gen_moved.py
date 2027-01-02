"""Writes crates/vs-data/src/moved.rs: which numbers of blocks, items and components of 26.3 have become which."""
import json

OLD, NEW = "26.3", "26.4.1"


def report(v, name):
    with open(f"reference/{v}/datagen/generated/reports/{name}.json", encoding="utf8") as f:
        return json.load(f)


def states(v):
    out = {}
    for block, b in report(v, "blocks").items():
        for s in b["states"]:
            p = s.get("properties", {})
            # New with 26.4, and off for everything older.
            if block == "minecraft:jukebox":
                p.setdefault("playlist_mode", "false")
            out[block, tuple(sorted(p.items()))] = s["id"]
    return out


def registry(v, name):
    return {k: e["protocol_id"] for k, e in report(v, "registries")[f"minecraft:{name}"]["entries"].items()}


def runs(old, new):
    out = []
    for name, a in sorted(old.items(), key=lambda x: x[1]):
        b = new[name]
        if out and out[-1][0] + out[-1][2] == a and out[-1][1] + out[-1][2] == b:
            out[-1][2] += 1
        else:
            out.append([a, b, 1])
    return out


text = f"""//! Numbers of {OLD} and what they are in {NEW}, for worlds that were saved by it. Written by tools/gen_moved.py.

use crate::State;

/// Old number, new number, how many in a row.
type Runs = &'static [(u16, u16, u16)];

"""
for name, old, new in [
    ("STATES", states(OLD), states(NEW)),
    ("ITEMS", registry(OLD, "item"), registry(NEW, "item")),
    ("COMPONENTS", registry(OLD, "data_component_type"), registry(NEW, "data_component_type")),
]:
    r = runs(old, new)
    text += f"#[rustfmt::skip]\nconst {name}: Runs = &[\n"
    for i in range(0, len(r), 8):
        text += "    " + ", ".join("({}, {}, {})".format(*x) for x in r[i : i + 8]) + ",\n"
    text += "];\n\n"
text += """fn find(runs: Runs, old: i32) -> Option<u16> {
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
"""
with open("crates/vs-data/src/moved.rs", "w", encoding="utf8", newline="\n") as f:
    f.write(text)
