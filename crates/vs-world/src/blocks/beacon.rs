//! Beacons.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use crate::block_entity::Data;
use crate::entity::living::Effect;
use crate::geo::{inflate, shifted};
use crate::chunk::Height;
use crate::pos::{BlockPos, PosExt};
use crate::update::Source;
use crate::world::World;
use vs_data::ids::{BlockTag, EFFECT_NAMES, Kind, block, effect, sound};
use vs_net::nbt::Compound;

#[derive(Clone, Debug, Default)]
pub struct Beacon {
    pub levels: i32,
    pub primary: Option<u8>,
    pub secondary: Option<u8>,
    /// How far a plugin has it reach, if it has a say.
    pub far: Option<f64>,
    /// The beam is checked ten blocks a tick: how far that got, and whether nothing was in the way so far.
    next: Option<i32>,
    clear: bool,
    shines: bool,
}

impl Beacon {
    pub fn nbt(&self) -> Compound {
        let mut c = Compound::new().with("Levels", self.levels);
        for (k, e) in [("primary_effect", self.primary), ("secondary_effect", self.secondary)] {
            if let Some(e) = e {
                c.set(k, format!("minecraft:{}", EFFECT_NAMES[e as usize]).as_str());
            }
        }
        c
    }

    /// Which level of the pyramid an effect takes.
    fn needs(e: Option<u8>) -> i32 {
        match e {
            None => 0,
            Some(effect::SPEED | effect::HASTE) => 1,
            Some(effect::RESISTANCE | effect::JUMP_BOOST) => 2,
            Some(effect::STRENGTH) => 3,
            Some(effect::REGENERATION) => 4,
            _ => i32::MAX,
        }
    }

    pub fn allows(&self, primary: Option<u8>, secondary: Option<u8>) -> bool {
        let (a, b) = (Self::needs(primary), Self::needs(secondary));
        !(secondary.is_some() && self.levels < 4) && a.max(b) <= self.levels && a < 4 && (b == 0 || b >= 4 || primary == secondary)
    }
}

pub fn of(w: &mut World, p: BlockPos) -> Option<&mut Beacon> {
    match &mut w.block_entity(p)?.data {
        Data::Beacon(b) => Some(b),
        _ => None,
    }
}

fn base(w: &World, p: BlockPos) -> i32 {
    let solid = |n: i32| {
        p.y - n >= w.low() && (-n..=n).all(|x| (-n..=n).all(|z| w.get(p.add(x, -n, z)).tag(BlockTag::BeaconBaseBlocks)))
    };
    (1..=4).take_while(|n| solid(*n)).count() as i32
}

pub fn tick(w: &mut World, p: BlockPos) {
    let top = w.height(Height::WorldSurface, p);
    let Some(b) = of(w, p) else { return };
    let mut b = std::mem::take(b);
    let mut y = b.next.unwrap_or(p.y);
    for _ in 0..10 {
        if y > top {
            break;
        }
        let s = w.get(BlockPos::new(p.x, y, p.z));
        let glass = matches!(s.kind(), Kind::BeaconBlock | Kind::StainedGlassBlock | Kind::StainedGlassPaneBlock);
        b.clear |= glass;
        if !glass && (!b.clear || s.info().dampening >= 15 && !s.is(block::BEDROCK)) {
            b.clear = false;
            y = top + 1;
            break;
        }
        y += 1;
    }
    let before = b.levels;
    let mut works = false;
    let tell = |w: &mut World, on: bool| w.rarely(None, Rare::Shines, |w, _| Event { number: on as i32 as f64, ..rare::at(w, p) });
    if w.env.game_time % 80 == 0 {
        if b.shines {
            b.levels = base(w, p);
            if (before > 0) != (b.levels > 0) {
                tell(w, b.levels > 0);
            }
        }
        works = b.levels > 0 && b.shines;
    }
    let play = |w: &mut World, s: u16| w.sound_at(None, p.center(), s, Source::Blocks, 1.0, 1.0);
    if works {
        help(w, p, &b);
        play(w, sound::BLOCK_BEACON_AMBIENT);
    }
    b.next = Some(y);
    if y > top {
        b.shines = std::mem::take(&mut b.clear);
        b.next = None;
        if before == 0 && b.levels > 0 {
            play(w, sound::BLOCK_BEACON_ACTIVATE);
            let c = p.corner();
            for id in w.entities.find(&[c[0] - 10.0, c[1] - 9.0, c[2] - 10.0, c[0] + 10.0, c[1] + 5.0, c[2] + 10.0], |o| o.player().is_some()) {
                w.feat(id, crate::advance::Feat::Beacon(b.levels));
            }
        } else if before > 0 && b.levels == 0 {
            play(w, sound::BLOCK_BEACON_DEACTIVATE);
        }
    }
    if let Some(at) = of(w, p) {
        *at = b;
    }
}

/// `applyEffects`.
fn help(w: &mut World, p: BlockPos, b: &Beacon) {
    let Some(first) = b.primary else { return };
    let same = b.primary == b.secondary;
    let time = (9 + b.levels * 2) * 20;
    let mut area = inflate(shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], p.corner()), [b.far.unwrap_or((b.levels * 10 + 10) as f64); 3]);
    area[4] += (w.high() - w.low()) as f64;
    let second = b.secondary.filter(|_| b.levels >= 4 && !same);
    let level = (b.levels >= 4 && same) as i32;
    for id in w.entities.find(&area, |e| e.player().is_some() && !e.is_spectator()) {
        w.with_entity(id, |w, e| {
            for (kind, level) in [Some((first, level)), second.map(|s| (s, 0))].into_iter().flatten() {
                if !w.rare_ok(Some(&mut *e), Rare::Beacon, |w, _| Event { screen: vs_data::data().entries("mob_effect")[kind as usize].clone(), number: time as f64, list: vec![level.to_string(), (kind == first).to_string()], ..rare::at(w, p) }) {
                    continue;
                }
                crate::rare::because("beacon", || e.add_effect_with(w, Effect { kind, time, level, ambient: true, visible: true }));
            }
        });
    }
}

crate::saved!(Beacon { levels, primary, secondary, next, clear, shines });
