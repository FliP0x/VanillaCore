//! The locator bar: where other players are, as `ServerWaypointManager` tells it.

use crate::entity::{Entity, Pose};
use crate::game::Game;
use crate::geo::{V3, dist2};
use crate::player::within;
use crate::pos::{BlockPos, ChunkPos};
use rustc_hash::FxHashMap;
use vs_data::ids::{attribute as attr, play_out};
use vs_data::Dimension;
use vs_net::Writer;

/// What a receiver last heard about somebody. How exact it is depends on the distance.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Link {
    Block(BlockPos),
    Chunk(ChunkPos),
    /// Only the direction.
    Angle(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Who {
    id: i32,
    uuid: u128,
    world: Dimension,
    pos: V3,
    block: BlockPos,
    chunk: ChunkPos,
    spectator: bool,
    dead: bool,
    /// The colour of the team.
    dot: Option<i32>,
    /// How far others can see this player, and how far this player sees.
    shown: f64,
    sees: f64,
    view: Option<(ChunkPos, i32)>,
}

#[derive(Default)]
pub struct Locator {
    players: Vec<Who>,
    /// By receiver and source.
    links: FxHashMap<(i32, i32), Link>,
}

const FAR: f32 = 332.0;

impl Who {
    fn of(e: &Entity, w: &crate::world::World) -> Option<Self> {
        let p = e.player()?;
        let shown = if e.pose == Pose::Crouching { 0.0 } else { e.attr(attr::WAYPOINT_TRANSMIT_RANGE) };
        Some(Self {
            id: e.id,
            uuid: e.uuid,
            world: w.env.dimension,
            dot: w.env.board.team(e.uuid).and_then(|t| t.dot()),
            pos: e.pos,
            block: e.block(),
            chunk: e.chunk(),
            spectator: e.is_spectator(),
            dead: e.is_dead(),
            shown,
            sees: e.attr(attr::WAYPOINT_RECEIVE_RANGE),
            view: p.view,
        })
    }

    fn distance(&self, to: &Who) -> f32 {
        dist2(self.pos, to.pos).sqrt() as f32
    }

    /// Whether `to` may not know about this player.
    fn hidden_from(&self, to: &Who) -> bool {
        if self.world != to.world || self.dead || self.shown <= 0.0 || to.sees <= 0.0 {
            return true;
        }
        !to.spectator && (self.spectator || self.distance(to) as f64 >= self.shown.min(to.sees))
    }

    fn angle_from(&self, to: &Who) -> f32 {
        vs_math::mth::atan2(to.pos[0] - self.pos[0], self.pos[2] - to.pos[2]) as f32
    }

    fn sees_chunk(&self, c: ChunkPos) -> bool {
        self.view.is_some_and(|(m, r)| within(m, r, c, 1))
    }

    fn link(&self, to: &Who) -> Option<Link> {
        if self.hidden_from(to) {
            None
        } else if self.distance(to) > FAR {
            Some(Link::Angle(self.angle_from(to)))
        } else if to.sees_chunk(self.chunk) {
            Some(Link::Block(self.block))
        } else {
            Some(Link::Chunk(self.chunk))
        }
    }

    /// The news for `to`: what to remember from now on, and whether it needs a new entry on the bar.
    fn follow(&self, to: &Who, old: Link) -> Option<(Link, bool)> {
        let (kept, broken) = match old {
            Link::Block(p) => {
                let q = self.block;
                (Link::Block(q), (p.x - q.x).abs() + (p.y - q.y).abs() + (p.z - q.z).abs() > 1)
            }
            Link::Chunk(c) => (Link::Chunk(self.chunk), (c.x - self.chunk.x).abs().max((c.z - self.chunk.z).abs()) > 1 || to.sees_chunk(c)),
            Link::Angle(a) => {
                let now = self.angle_from(to);
                let kept = if (now - a).abs() > 0.008_726_646 { now } else { a };
                (Link::Angle(kept), to.sees_chunk(self.chunk) || self.distance(to) <= FAR)
            }
        };
        if broken || self.hidden_from(to) { self.link(to).map(|l| (l, true)) } else { Some((kept, false)) }
    }
}

/// `ClientboundTrackedWaypointPacket`: 0 adds, 1 removes, 2 updates.
fn packet(what: i32, uuid: u128, dot: Option<i32>, link: Option<Link>) -> Writer {
    let mut w = Writer::packet(play_out::WAYPOINT);
    w.varint(what).bool(true).uuid(uuid).str("minecraft:default").bool(dot.is_some());
    dot.iter().for_each(|c| _ = w.u8((c >> 16) as u8).u8((c >> 8) as u8).u8(*c as u8));
    match link {
        None => w.varint(0),
        Some(Link::Block(p)) => w.varint(1).varint(p.x).varint(p.y).varint(p.z),
        Some(Link::Chunk(c)) => w.varint(2).varint(c.x).varint(c.z),
        Some(Link::Angle(a)) => w.varint(3).f32(a),
    };
    w
}

impl Game {
    /// Tells everybody where the others went during this tick.
    pub(crate) fn locate(&mut self) {
        let mut now: Vec<Who> = Vec::new();
        if self.world.env.rules.locator_bar {
            now.extend(self.islands().flat_map(|w| w.entities.players.iter().filter_map(|p| Who::of(w.entities.get(*p)?, w))));
            now.sort_unstable_by_key(|w| w.id);
        }
        if now.is_empty() && self.locator.links.is_empty() {
            self.locator.players = now;
            return;
        }
        let Locator { players: before, links } = &mut self.locator;
        let find = |l: &[Who], id: i32| l.binary_search_by_key(&id, |w| w.id).ok();
        let mut news: Vec<(i32, Writer)> = Vec::new();
        if before.iter().any(|w| find(&now, w.id).is_none()) {
            links.retain(|(to, of), _| {
                let stays = find(&now, *of).is_some();
                if let (false, Some(i)) = (stays, find(before, *of)) {
                    news.push((*to, packet(1, before[i].uuid, None, None)));
                }
                stays && find(&now, *to).is_some()
            });
        }
        let moved: Vec<bool> = now.iter().map(|w| find(before, w.id).is_none_or(|i| before[i] != *w)).collect();
        for (to, to_moved) in now.iter().zip(&moved) {
            for (of, of_moved) in now.iter().zip(&moved) {
                if of.id == to.id || !(*to_moved || *of_moved) {
                    continue;
                }
                let key = (to.id, of.id);
                match links.get_mut(&key) {
                    None => {
                        if let Some(l) = of.link(to) {
                            news.push((to.id, packet(0, of.uuid, of.dot, Some(l))));
                            links.insert(key, l);
                        }
                    }
                    Some(old) => match of.follow(to, *old) {
                        Some((l, new)) => {
                            let new = new || find(before, of.id).is_some_and(|i| before[i].dot != of.dot);
                            if new || l != *old {
                                news.push((to.id, packet(if new { 0 } else { 2 }, of.uuid, of.dot, Some(l))));
                            }
                            *old = l;
                        }
                        None => {
                            news.push((to.id, packet(1, of.uuid, None, None)));
                            links.remove(&key);
                        }
                    },
                }
            }
        }
        *before = now;
        for (to, w) in news {
            if let Some(p) = self.home(to).entities.player(to) {
                p.send(&w);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(id: i32, x: f64) -> Who {
        let chunk = ChunkPos::new((x.floor() as i32) >> 4, 0);
        Who { id, uuid: id as u128, world: Dimension::Overworld, pos: [x, 64.0, 0.0], block: BlockPos::new(x.floor() as i32, 64, 0), chunk, spectator: false, dead: false, dot: None, shown: 6e7, sees: 6e7, view: Some((chunk, 10)) }
    }

    #[test]
    fn precision_falls_with_distance() {
        let me = at(1, 0.5);
        assert_eq!(at(2, 20.5).link(&me), Some(Link::Block(BlockPos::new(20, 64, 0))));
        assert_eq!(at(2, 300.5).link(&me), Some(Link::Chunk(ChunkPos::new(18, 0))));
        // South is 0 and west a quarter turn, like the direction players look in.
        assert_eq!(at(2, -1000.0).link(&me), Some(Link::Angle(std::f32::consts::FRAC_PI_2)));
        assert_eq!(Who { shown: 0.0, ..at(2, 5.0) }.link(&me), None);
        assert_eq!(Who { spectator: true, ..at(2, 5.0) }.link(&me), None);
        assert_eq!(Who { world: Dimension::Nether, ..at(2, 5.0) }.link(&me), None);
        assert!(at(2, 5.0).link(&Who { spectator: true, sees: 6e7, ..me }).is_some());
    }

    #[test]
    fn steps_update_and_jumps_start_over() {
        let me = at(1, 0.5);
        let old = Link::Block(BlockPos::new(20, 64, 0));
        assert_eq!(at(2, 20.9).follow(&me, old), Some((old, false)));
        assert_eq!(at(2, 21.1).follow(&me, old), Some((Link::Block(BlockPos::new(21, 64, 0)), false)));
        assert_eq!(at(2, 24.1).follow(&me, old), Some((Link::Block(BlockPos::new(24, 64, 0)), true)));
        assert_eq!(at(2, 300.5).follow(&me, old), Some((Link::Chunk(ChunkPos::new(18, 0)), true)));
        assert_eq!(Who { dead: true, ..at(2, 20.9) }.follow(&me, old), None);
    }
}
