//! Cities in the End, with their bridges and ships.

use super::paint::stamp;
use super::{Area, Part, Piece, Plan, Site};
use crate::blocks::container;
use crate::feature::Files;
use crate::feature::template::{Change, Template, Way, turned_pos};
use crate::pos::{BlockPos, Dir, PosExt};
use std::sync::{Arc, LazyLock};
use vs_data::ids::block;
use vs_math::random::{LegacyRandom, RandomSource};
use vs_net::nbt::{Compound, Nbt};

#[derive(Clone)]
struct Bit {
    what: Arc<Template>,
    at: BlockPos,
    turns: u8,
    /// Whether air of the template replaces what is there.
    over: bool,
    area: Area,
    /// Pieces with the same number belong together and may touch.
    group: i32,
}

struct City<'a> {
    files: &'a Files,
    r: &'a mut LegacyRandom,
    has_ship: bool,
}

#[derive(Clone, Copy)]
enum Section {
    House([i32; 3]),
    Tower,
    Bridge,
    Fat,
}

type List = Vec<Bit>;

/// Where bridges leave a tower, and which way they turn.
const DOORS: [(u8, [i32; 3]); 4] = [(0, [1, -1, 0]), (1, [6, -1, 1]), (3, [0, -1, 5]), (2, [5, -1, 6])];
const FAT_DOORS: [(u8, [i32; 3]); 4] = [(0, [4, -1, 0]), (1, [12, -1, 4]), (3, [0, -1, 8]), (2, [8, -1, 12])];

impl City<'_> {
    fn bit(&self, name: &str, at: BlockPos, turns: u8, over: bool) -> Option<Bit> {
        let what = self.files.template(&format!("end_city/{name}")).ok()?;
        let area = Area::of(what.bounds(at, turns));
        Some(Bit { what, at, turns, over, area, group: 0 })
    }

    /// Adds a piece that is joined to another one. Returns its number.
    fn put(&self, list: &mut List, to: &Bit, [x, y, z]: [i32; 3], name: &str, turns: u8, over: bool) -> Option<Bit> {
        let v = turned_pos(BlockPos::new(x, y, z), to.turns);
        let new = self.bit(name, to.at.add(v.x, v.y, v.z), turns & 3, over)?;
        list.push(new.clone());
        Some(new)
    }

    /// Builds a section and keeps it if it has room. `None` if a file is missing.
    fn grow(&mut self, what: Section, depth: i32, from: &Bit, list: &mut List) -> Option<bool> {
        if depth > 8 {
            return Some(false);
        }
        let mut new = List::new();
        let done = match what {
            Section::House(at) => self.house(depth, from, at, &mut new)?,
            Section::Tower => self.tower(depth, from, &mut new)?,
            Section::Bridge => self.bridge(depth, from, &mut new)?,
            Section::Fat => self.fat_tower(depth, from, &mut new)?,
        };
        if !done {
            return Some(false);
        }
        let group = self.r.next_int();
        // Only the first piece in the way counts.
        let blocked = |b: &Bit| list.iter().find(|o| o.area.meets(&b.area)).is_some_and(|o| o.group != from.group);
        if new.iter().any(blocked) {
            return Some(false);
        }
        list.extend(new.into_iter().map(|b| Bit { group, ..b }));
        Some(true)
    }

    fn house(&mut self, depth: i32, from: &Bit, at: [i32; 3], out: &mut List) -> Option<bool> {
        let t = from.turns;
        let base = self.put(out, from, at, "base_floor", t, true)?;
        let roof = match self.r.next_int_bounded(3) {
            0 => {
                self.put(out, &base, [-1, 4, -1], "base_roof", t, true)?;
                return Some(true);
            }
            1 => {
                let b = self.put(out, &base, [-1, 0, -1], "second_floor_2", t, false)?;
                self.put(out, &b, [-1, 8, -1], "second_roof", t, false)?
            }
            _ => {
                let b = self.put(out, &base, [-1, 0, -1], "second_floor_2", t, false)?;
                let b = self.put(out, &b, [-1, 4, -1], "third_floor_2", t, false)?;
                self.put(out, &b, [-1, 8, -1], "third_roof", t, true)?
            }
        };
        self.grow(Section::Tower, depth + 1, &roof, out)?;
        Some(true)
    }

    fn doors(&mut self, depth: i32, from: &Bit, doors: &[(u8, [i32; 3]); 4], out: &mut List) -> Option<()> {
        for (turn, at) in doors {
            if self.r.next_bool() {
                let start = self.put(out, from, *at, "bridge_end", from.turns + turn, true)?;
                self.grow(Section::Bridge, depth + 1, &start, out)?;
            }
        }
        Some(())
    }

    fn tower(&mut self, depth: i32, from: &Bit, out: &mut List) -> Option<bool> {
        let t = from.turns;
        let at = [3 + self.r.next_int_bounded(2), -3, 3 + self.r.next_int_bounded(2)];
        let base = self.put(out, from, at, "tower_base", t, true)?;
        let mut last = self.put(out, &base, [0, 7, 0], "tower_piece", t, true)?;
        let mut with_doors = (self.r.next_int_bounded(3) == 0).then(|| last.clone());
        let high = 1 + self.r.next_int_bounded(3);
        for i in 0..high {
            last = self.put(out, &last, [0, 4, 0], "tower_piece", t, true)?;
            if i < high - 1 && self.r.next_bool() {
                with_doors = Some(last.clone());
            }
        }
        if let Some(b) = with_doors {
            self.doors(depth, &b, &DOORS, out)?;
        } else if depth != 7 {
            return self.grow(Section::Fat, depth + 1, &last, out);
        }
        self.put(out, &last, [-1, 4, -1], "tower_top", t, true)?;
        Some(true)
    }

    fn bridge(&mut self, depth: i32, from: &Bit, out: &mut List) -> Option<bool> {
        let t = from.turns;
        let long = self.r.next_int_bounded(4) + 1;
        let mut last = self.put(out, from, [0, 0, -4], "bridge_piece", t, true)?;
        // Never the number of what comes later, so it is in the way of that.
        out.last_mut()?.group = -1;
        let mut y = 0;
        for _ in 0..long {
            let (name, z, up) = if self.r.next_bool() {
                ("bridge_piece", -4, 0)
            } else if self.r.next_bool() {
                ("bridge_steep_stairs", -4, 4)
            } else {
                ("bridge_gentle_stairs", -8, 4)
            };
            last = self.put(out, &last, [0, y, z], name, t, true)?;
            y = up;
        }
        if !self.has_ship && self.r.next_int_bounded(10 - depth) == 0 {
            let at = [-8 + self.r.next_int_bounded(8), y, -70 + self.r.next_int_bounded(10)];
            self.put(out, &last, at, "ship", t, true)?;
            self.has_ship = true;
        } else if !self.grow(Section::House([-3, y + 1, -11]), depth + 1, &last, out)? {
            return Some(false);
        }
        self.put(out, &last, [4, y, 0], "bridge_end", t + 2, true)?;
        Some(true)
    }

    fn fat_tower(&mut self, depth: i32, from: &Bit, out: &mut List) -> Option<bool> {
        let t = from.turns;
        let base = self.put(out, from, [-3, 4, -3], "fat_tower_base", t, true)?;
        let mut last = self.put(out, &base, [0, 4, 0], "fat_tower_middle", t, true)?;
        for _ in 0..2 {
            if self.r.next_int_bounded(3) == 0 {
                break;
            }
            last = self.put(out, &last, [0, 8, 0], "fat_tower_middle", t, true)?;
            self.doors(depth, &last, &FAT_DOORS, out)?;
        }
        self.put(out, &last, [-2, 8, -2], "fat_tower_top", t, true)?;
        Some(true)
    }
}

pub fn lay_out(p: &mut Plan) -> Option<Vec<Piece>> {
    let (x, z) = (p.chunk.x * 16 + 7, p.chunk.z * 16 + 7);
    if !p.may_fit(x, z) {
        return None;
    }
    let turns = p.r.next_int_bounded(4) as u8;
    let (dx, dz) = [(5, 5), (-5, 5), (-5, -5), (5, -5)][turns as usize];
    let y = [(0, 0), (0, dz), (dx, 0), (dx, dz)].iter().map(|(a, b)| p.height(x + a, z + b, false) - 1).min()?;
    let at = BlockPos::new(x, y, z);
    if y < 60 || !p.fits(at) {
        return None;
    }
    let mut c = City { files: &p.all.files, r: &mut p.r, has_ship: false };
    let mut list = List::new();
    let base = c.bit("base_floor", at, turns, true)?;
    list.push(base.clone());
    let b = c.put(&mut list, &base, [-1, 0, -1], "second_floor_1", turns, false)?;
    let b = c.put(&mut list, &b, [-1, 4, -1], "third_floor_1", turns, false)?;
    let b = c.put(&mut list, &b, [-1, 8, -1], "third_roof", turns, true)?;
    c.grow(Section::Tower, 1, &b, &mut list)?;
    Some(list.into_iter().map(|b| Piece::new(b.area, b)).collect())
}

/// Leaves out these blocks.
fn all_but(blocks: &[u16]) -> Change {
    Change::Skip((0..vs_data::data().blocks.len()).map(|b| blocks.contains(&(b as u16))).collect())
}

impl Part for Bit {
    fn place(&self, s: &mut Site, _: &Area) {
        static OVER: LazyLock<[Change; 2]> = LazyLock::new(|| [all_but(&[block::STRUCTURE_BLOCK, block::AIR]), all_but(&[block::STRUCTURE_BLOCK])]);
        let turns = self.turns;
        let way = Way { turns, changes: vec![&OVER[self.over as usize]], ..Way::default() };
        stamp(s, &self.what, self.at, way, |s, name, p| {
            if name.starts_with("Chest") {
                let p = p.rel(Dir::Down);
                if s.area.has(p) {
                    container::set_loot(s.w, s.r, p, "chests/end_city_treasure");
                }
            } else if name.starts_with("Sentry") {
                s.w.born(Compound::new().with("id", "minecraft:shulker"), p.foot(), 0.0);
            } else if name.starts_with("Elytra") {
                let face = [Dir::South, Dir::West, Dir::North, Dir::East][turns as usize];
                let (x, _, z) = face.offset();
                let c = p.center();
                let frame = Compound::new()
                    .with("id", "minecraft:item_frame")
                    .with("Facing", face as i8)
                    .with("Item", Compound::new().with("id", "minecraft:elytra").with("count", 1))
                    .with("block_pos", Nbt::IntArray(vec![p.x, p.y, p.z]));
                s.w.born(frame, [c[0] - 0.46875 * x as f64, c[1], c[2] - 0.46875 * z as f64], face.yaw());
            }
        });
    }
}
