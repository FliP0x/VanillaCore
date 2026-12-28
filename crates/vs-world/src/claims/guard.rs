//! What claims keep from happening. All of it only reads, so islands can ask at any time.

use super::{Claim, Trust, EXPLOSIONS, FIRE_DAMAGE, FIRE_SPREAD, MOB_GRIEFING, RAIDS};
use crate::entity::{Body, Entity, Harm};
use crate::pos::{BlockPos, ChunkPos, PosExt};
use crate::world::World;
use vs_data::data;
use vs_data::ids::{DamageTag, entity};
use vs_net::nbt::Compound;

impl World {
    #[inline]
    fn land_at(&self, c: ChunkPos) -> Option<Claim> {
        self.land.at((self.env.dimension, c))
    }

    #[inline]
    fn land_forbids(&self, c: ChunkPos, what: u8) -> bool {
        self.land.forbids((self.env.dimension, c), what)
    }

    /// Whether somebody else's claim keeps this player from changing the place.
    #[inline]
    pub fn protected(&self, p: BlockPos, who: u128) -> bool {
        !self.land.off && self.land_at(p.chunk()).is_some_and(|c| !self.land.trusts(c.owner, who))
    }

    /// Whether the owner of the land lets a friend do at least this much.
    pub fn trusted(&self, p: BlockPos, who: u128, with: Trust) -> bool {
        self.land_at(p.chunk()).and_then(|c| self.land.trust(c.owner, who)).is_some_and(|t| t >= with)
    }

    /// Whether a click on this block only opens something that friends may open.
    pub fn may_open(&self, p: BlockPos, who: u128) -> bool {
        use vs_data::ids::Kind::*;
        let need = match self.get(p).kind() {
            DoorBlock | WeatheringCopperDoorBlock | TrapDoorBlock | WeatheringCopperTrapDoorBlock | FenceGateBlock | ButtonBlock | LeverBlock => Trust::Doors,
            _ if self.holder_at(p, false).is_some() => Trust::Chests,
            _ => return false,
        };
        self.trusted(p, who, need)
    }

    /// The same for things that reach far, which also have to stay away from the chunks next to a claim.
    pub fn protected_around(&self, p: BlockPos, who: u128) -> bool {
        !self.land.off && !self.land.is_empty() && around(p.chunk()).any(|c| self.land_at(c).is_some_and(|c| !self.land.trusts(c.owner, who)))
    }

    /// Whether mobs may change blocks here.
    #[inline]
    pub fn griefing(&self, p: BlockPos) -> bool {
        self.env.rules.mob_griefing && (self.land.is_empty() || !around(p.chunk()).any(|c| self.land_forbids(c, MOB_GRIEFING)))
    }

    #[inline]
    pub fn blast_proof(&self, p: BlockPos) -> bool {
        self.land_forbids(p.chunk(), EXPLOSIONS)
    }

    #[inline]
    pub fn fire_proof(&self, p: BlockPos) -> bool {
        self.land_forbids(p.chunk(), FIRE_SPREAD)
    }

    #[inline]
    pub fn raid_proof(&self, p: BlockPos) -> bool {
        self.land_forbids(p.chunk(), RAIDS)
    }

    /// Whether a machine or fluid at `a` must not reach over to `b`, on the land of somebody else.
    #[inline]
    pub fn fenced(&self, a: BlockPos, b: BlockPos) -> bool {
        let (from, to) = (a.chunk(), b.chunk());
        if self.land.off || self.land.is_empty() || from == to {
            return false;
        }
        let Some(to) = self.land_at(to) else { return false };
        self.land_at(from).is_none_or(|f| !self.land.trusts(to.owner, f.owner))
    }

    /// The account behind an entity: a player, or whoever threw or shot it.
    fn behind(&self, e: &Entity) -> Option<u128> {
        match &e.body {
            Body::Player(_) => Some(e.uuid),
            Body::Shot(s) => self.account(s.owner?),
            _ => None,
        }
    }

    /// Players are looked up in the list of everyone, as they may be out of the world while they act.
    fn account(&self, id: i32) -> Option<u128> {
        self.land.online.iter().find(|o| o.0 == id).map(|o| o.1)
    }

    /// Whether a plate, wire or button on claimed land ignores the entity.
    pub fn stranger(&self, p: BlockPos, e: &Entity) -> bool {
        !self.land.is_empty() && self.behind(e).is_some_and(|who| self.protected(p, who) && !self.trusted(p, who, Trust::Doors))
    }

    /// Whether a claim saves the entity from harm.
    pub fn sheltered(&self, e: &Entity, by: &Harm) -> bool {
        let here = e.block();
        let Some(c) = self.land_at(here.chunk()) else { return false };
        if self.land.off || !e.is_property() {
            return false;
        }
        if data().damage_tag(DamageTag::IsExplosion, by.kind) && self.blast_proof(here)
            || data().damage_tag(DamageTag::IsFire, by.kind) && self.land_forbids(here.chunk(), FIRE_DAMAGE)
        {
            return true;
        }
        let Some(id) = by.by.or(by.direct) else { return false };
        if let Some(who) = self.account(id) {
            return !self.land.trusts(c.owner, who);
        }
        use entity::*;
        self.raid_proof(here) && by.foe(self).is_some_and(|a| matches!(a.who.kind, PILLAGER | VINDICATOR | EVOKER | RAVAGER | WITCH | ILLUSIONER))
    }
}

impl Entity {
    /// Peaceful creatures, carts and decorations belong to the land they are on. Boats and monsters do not.
    pub fn is_property(&self) -> bool {
        match &self.body {
            Body::Mob(_) => self.info().category != "monster",
            Body::Vehicle(_) => !self.is_boat(),
            _ => false,
        }
    }

    /// Tells a player why nothing happened.
    pub fn refuse(&mut self) {
        if self.player().is_some() {
            self.p().hint(Compound::new().with("text", "This land is claimed by somebody else").with("color", "red").into());
        }
    }
}

fn around(c: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    (0..9).map(move |i| ChunkPos::new(c.x + i % 3 - 1, c.z + i / 3 - 1))
}
