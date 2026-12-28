//! End gateways.

pub use crate::block_entity::Data;
use crate::pos::BlockPos;
use crate::world::World;
use vs_net::nbt::{Compound, Nbt};

#[derive(Clone, Debug, Default)]
pub struct Gateway {
    pub age: i64,
    /// Ticks until somebody else can go through.
    pub wait: i32,
    pub exit: Option<BlockPos>,
    /// Arrives right at `exit` instead of on the highest block around it.
    pub exact: bool,
}

impl Gateway {
    pub fn nbt(&self) -> Compound {
        let mut c = Compound::new().with("Age", self.age);
        if let Some(p) = self.exit {
            c.set("exit_portal", vec![p.x, p.y, p.z]);
        }
        if self.exact {
            c.set("ExactTeleport", true);
        }
        c
    }

    pub fn read(c: &Compound) -> Self {
        let exit = match c.get("exit_portal") {
            Some(Nbt::IntArray(v)) if v.len() == 3 => Some(BlockPos::new(v[0], v[1], v[2])),
            _ => None,
        };
        Self { age: c.int("Age").unwrap_or(0), wait: 0, exit, exact: c.int("ExactTeleport") == Some(1) }
    }
}

fn gateway(w: &mut World, p: BlockPos) -> Option<&mut Gateway> {
    match &mut w.block_entity(p)?.data {
        Data::Gateway(g) => Some(g),
        _ => None,
    }
}

/// `triggerCooldown`: closes it for two seconds, which clients show as a beam.
pub fn rest(w: &mut World, p: BlockPos) {
    let Some(g) = gateway(w, p) else { return };
    g.wait = 40;
    w.event(p, vs_data::ids::block::END_GATEWAY, 1, 0);
    w.block_entity_changed(p);
}

/// `portalTick`.
pub fn tick(w: &mut World, p: BlockPos) {
    let Some(g) = gateway(w, p) else { return };
    g.age += 1;
    if g.wait > 0 {
        g.wait -= 1;
    } else if g.age % 2400 == 0 {
        rest(w, p);
    }
}
