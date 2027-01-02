//! A connected player.

use crate::rare::{self, Rare};
use vs_plugin::kit::{Event, On};
use crate::entity::living::Gear;
use crate::entity::physics::{Mover, Mover3};
use crate::entity::{Body, Entity, Harm, Pose};
use crate::geo::{Aabb, V3, add, flat2, grow, inflate, len, len2, overlap, sub};
use crate::inventory::Inventory;
use crate::item::Stack;
use crate::menu::{self, Menu};
use crate::pos::{BlockPos, ChunkPos, PosExt};
use crate::stats::Stat;
use crate::world::World;
use rustc_hash::FxHashSet;
use vs_data::{Dimension, data};
use vs_data::ids::{attribute as attr, custom_stat, damage, entity, play_in, play_out, sound};
use vs_math::mth;
use vs_math::random::RandomSource;
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Result, Writer, frame};

/// Packets at least this long are compressed.
pub const COMPRESSION: usize = 256;

#[derive(Clone, Debug)]
pub struct Profile {
    pub uuid: u128,
    pub name: String,
    /// Name, value and signature, such as the skin.
    pub properties: Vec<(String, String, Option<String>)>,
    pub operator: bool,
}

impl Profile {
    /// As a head wears it.
    pub fn on_head(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.bool(true).uuid(self.uuid).str(&self.name);
        self.write_properties(&mut w);
        w.u8(0).u8(0).u8(0).u8(0);
        w.0
    }

    pub fn write_properties(&self, w: &mut Writer) {
        w.varint(self.properties.len() as i32);
        for (name, value, signature) in &self.properties {
            w.str(name).str(value).bool(signature.is_some());
            if let Some(s) = signature {
                w.str(s);
            }
        }
    }
}

/// The settings a client reports.
#[derive(Clone, Debug)]
pub struct Settings {
    pub view_distance: i32,
    pub skin_parts: u8,
    pub left_handed: bool,
    pub language: String,
    /// From where they play. Not something they say themselves.
    pub address: String,
}

/// Whether plugins let somebody change the game mode, or fly.
pub fn may_mode(e: &mut Entity, w: &mut World, to: &str) -> bool {
    !w.heeds(On::Mode) || crate::plugins::allow(e, w, Event { text: to.into(), ..crate::plugins::event(On::Mode) })
}

fn client(e: &mut Entity, w: &mut World, what: &str, more: String) {
    if w.heeds(On::Client) {
        crate::plugins::tell(Some(e), w, Event { text: what.into(), list: vec![more], ..crate::plugins::event(On::Client) });
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self { view_distance: 8, skin_parts: 0x7F, left_handed: false, language: String::new(), address: String::new() }
    }
}

impl Settings {
    pub fn read(r: &mut Reader) -> Result<Self> {
        let language = r.str(16)?.to_owned();
        let view_distance = r.u8()? as i8 as i32;
        r.varint()?;
        r.bool()?;
        let skin_parts = r.u8()?;
        let left_handed = r.varint()? == 0;
        r.bool()?;
        r.bool()?;
        r.varint()?;
        Ok(Self { view_distance, skin_parts, left_handed, language, address: String::new() })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

impl Mode {
    pub fn from_id(i: i32) -> Option<Mode> {
        [Mode::Survival, Mode::Creative, Mode::Adventure, Mode::Spectator].get(i as usize).copied()
    }

    pub fn name(self) -> &'static str {
        ["survival", "creative", "adventure", "spectator"][self as usize]
    }

    pub fn invulnerable(self) -> bool {
        matches!(self, Mode::Creative | Mode::Spectator)
    }

    pub fn may_fly(self) -> bool {
        self.invulnerable()
    }

    pub fn may_build(self) -> bool {
        matches!(self, Mode::Survival | Mode::Creative)
    }
}

#[derive(Clone, Debug)]
pub struct Food {
    pub level: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub timer: i32,
}

impl Default for Food {
    fn default() -> Self {
        Self { level: 20, saturation: 5.0, exhaustion: 0.0, timer: 0 }
    }
}

impl Food {
    pub fn eat(&mut self, nutrition: i32, saturation: f32) {
        self.level = (self.level + nutrition).clamp(0, 20);
        self.saturation = (self.saturation + saturation).clamp(0.0, self.level as f32);
    }
}

/// The block a player is breaking.
#[derive(Clone, Debug, Default)]
pub struct Dig {
    pub active: bool,
    pub at: BlockPos,
    pub since: i32,
    pub side: u8,
    pub shown: i32,
    /// A block whose breaking goes on although the client already finished it.
    pub late: Option<(BlockPos, i32)>,
    pub ticks: i32,
}

/// Where a player comes back after death: a bed, an anchor, or a place set by a command.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Home {
    pub world: Dimension,
    pub at: BlockPos,
    pub yaw: f32,
    pub forced: bool,
}

pub struct Player {
    pub profile: Profile,
    /// The name, for the history.
    pub handle: std::sync::Arc<str>,
    pub settings: Settings,
    pub mode: Mode,
    /// The one before.
    pub mode_before: Option<Mode>,
    pub flying: bool,
    /// A plugin lets them fly, whatever their game mode.
    pub let_fly: bool,
    /// Whom a plugin hides from them.
    pub hidden: rustc_hash::FxHashSet<u128>,
    /// What a plugin lets them keep when they come back: things and levels.
    pub keeps: Option<(bool, bool)>,
    /// How fast they walk and fly, as Mojang's clients count it. Only plugins change it.
    pub speeds: [f32; 2],
    pub operator: bool,
    pub loaded: bool,
    /// Ticks until the client counts as loaded even if it never says so.
    pub load_wait: u8,
    /// Packets to send at the end of the tick, already framed.
    pub out: Vec<frame::Outgoing>,
    pub gone: bool,
    pub wants_respawn: bool,
    /// Commands and chat lines waiting for the server.
    pub said: Vec<Said>,
    /// Answered block changes, up to this number.
    pub ack: i32,

    teleport: Option<V3>,
    teleport_id: i32,
    teleported_at: i32,
    first_good: V3,
    last_good: V3,
    moves: i32,
    /// Whether the client already said where it is in this tick of its own.
    stepped: bool,
    moved_now: bool,
    /// How the client moved since the last tick.
    pub known_move: V3,

    /// Center and radius of the chunks this player sees.
    pub view: Option<(ChunkPos, i32)>,
    pub sent: FxHashSet<ChunkPos>,
    pub waiting: FxHashSet<ChunkPos>,
    batches_open: i32,
    max_open: i32,
    per_tick: f32,
    quota: f32,
    pub keep_alive: Option<(i64, i64)>,
    pub latency: i32,
    /// Lines of the performance overlay, if it is on.
    pub overlay: Option<Vec<vs_net::nbt::Compound>>,
    /// What AppleSkin knows, if the client has it: saturation, exhaustion, and whether players heal.
    pub appleskin: Option<(f32, f32, bool)>,

    pub inv: Inventory,
    /// What plugins have heard is in it.
    pub slots_told: Vec<Stack>,
    pub ender: Vec<Stack>,
    /// The player's own inventory screen. It is always there.
    pub own_menu: Menu,
    pub book: crate::book::Book,
    pub feats: crate::advance::Progress,
    pub counts: crate::stats::Counts,
    pub seen: crate::score::Seen,
    /// Whose effects the client knows because of riding it, and those effects with their ends.
    mounted: (i32, Vec<(crate::entity::living::Effect, i32)>),
    /// Falling only counts from this height, after a wind charge or a blow with a mace.
    pub cushion: Option<f64>,
    /// Ticks for which standing somewhere does not end that.
    pub grace: i32,
    /// The next landing stirs up more dust.
    pub dusty: bool,
    /// Another open screen.
    pub menu: Option<Menu>,
    pub menu_id: u8,
    pub food: Food,
    pub xp_level: i32,
    pub xp_progress: f32,
    pub xp_total: i32,
    pub xp_delay: i32,
    level_up_at: i32,
    /// Whose eyes a spectator looks through.
    pub camera: Option<i32>,
    pub enchant_seed: i32,
    pub score: i32,
    /// After how many ticks they heal when full, heal when not hungry, and starve.
    pub paces: [i32; 3],
    /// The keys held down, as the client tells them.
    pub keys: u8,
    pub dig: Dig,
    /// Ticks since the last hit.
    pub charge: i32,
    last_held: Stack,
    pub sleep: i32,
    pub warnings: crate::sculk::Warnings,
    /// Where a raid will start when the omen runs out.
    pub omen_at: Option<BlockPos>,
    /// Parrots on the left and the right shoulder, and since when.
    pub perched: [Option<vs_net::nbt::Compound>; 2],
    pub perched_at: i64,
    pub respawn: Option<Home>,
    /// Has seen the end of the game, and is watching it right now.
    pub seen_credits: bool,
    pub credits: bool,
    pub died_at: Option<(Dimension, BlockPos)>,
    /// Where the player went into the Nether.
    pub nether_from: Option<V3>,
    /// Items that cannot be used again before a certain tick.
    pub cooldowns: Vec<(u16, i32)>,
    shown_health: (f32, i32, bool),
    pub shown_xp: i32,
    pub fishing: Option<i32>,
    /// When they last did something themselves, by the server's clock, and whether that was long ago.
    pub touched: i64,
    pub idle: bool,
    /// Whether everything this player says goes to the party.
    pub to_party: bool,
    pub marked_idle: bool,
    /// What lay in an open window when this player was saved the last time, to be given back.
    pub aside: Vec<Stack>,
    /// What plugins keep for this player.
    pub plugins: crate::plugins::Store,
    /// Holds the key that fells whole trees and mines whole veins.
    pub eager: bool,
    /// Until this tick, clicks of a hand still belong to the last one.
    pub calm: i64,
    /// Where they last stood on firm ground.
    pub stood: Option<(Dimension, V3)>,
    /// What they did since it was last added up.
    pub tally: crate::people::Tally,
    /// The columns their player list shows.
    pub listed: Option<Vec<(String, Nbt)>>,
    /// A cart or trader whose screen opens after the current packet.
    pub wants_cart: Option<i32>,
}

pub enum Said {
    /// Asks what may come next in a command of a plugin.
    Complete(i32, String),
    /// Clicked on another player while sneaking.
    Trade(i32),
    /// Clicked on a lodestone.
    Stone(BlockPos),
    /// A button of a dialog, with what was typed into it.
    Button(String, Option<Compound>),
    Chat(String),
    Command(String),
    /// From our own map mod.
    Map(Vec<u8>),
    /// What an operator entered in the dashboard.
    Form(vs_net::nbt::Compound),
}

impl Player {
    /// `setIgnoreFallDamageFromCurrentImpulse`.
    pub fn shield_fall(&mut self, y: f64) {
        self.grace = self.grace.max(40);
        self.cushion = Some(y);
    }

    pub fn new(profile: Profile, settings: Settings) -> Self {
        let operator = profile.operator;
        Self {
            handle: profile.name.as_str().into(),
            slots_told: Vec::new(),
            profile,
            settings,
            mode: if operator { Mode::Creative } else { Mode::Survival },
            flying: false,
            let_fly: false,
            hidden: Default::default(),
            keeps: None,
            speeds: [0.1, 0.05],
            operator,
            loaded: false,
            load_wait: 60,
            out: Vec::new(),
            gone: false,
            wants_respawn: false,
            said: Vec::new(),
            ack: -1,
            teleport: None,
            teleport_id: 0,
            teleported_at: 0,
            first_good: [0.0; 3],
            last_good: [0.0; 3],
            moves: 0,
            stepped: false,
            moved_now: false,
            known_move: [0.0; 3],
            view: None,
            sent: FxHashSet::default(),
            waiting: FxHashSet::default(),
            batches_open: 0,
            max_open: 1,
            per_tick: 9.0,
            quota: 0.0,
            keep_alive: None,
            latency: 0,
            overlay: None,
            appleskin: None,
            inv: Inventory::default(),
            ender: vec![Stack::EMPTY; 27],
            own_menu: Menu::inventory(),
            feats: Default::default(),
            counts: Default::default(),
            mounted: (0, Vec::new()),
            cushion: None,
            grace: 0,
            dusty: false,
            book: Default::default(),
            menu: None,
            menu_id: 0,
            food: Food::default(),
            seen: Default::default(),
            xp_level: 0,
            xp_progress: 0.0,
            xp_total: 0,
            xp_delay: 0,
            level_up_at: 0,
            camera: None,
            enchant_seed: 0,
            score: 0,
            paces: [10, 80, 80],
            keys: 0,
            dig: Dig::default(),
            charge: 0,
            last_held: Stack::EMPTY,
            sleep: 0,
            warnings: Default::default(),
            omen_at: None,
            perched: [None, None],
            perched_at: 0,
            respawn: None,
            seen_credits: false,
            credits: false,
            died_at: None,
            mode_before: None,
            nether_from: None,
            cooldowns: Vec::new(),
            shown_health: (-1.0, -1, false),
            shown_xp: -1,
            fishing: None,
            touched: 0,
            idle: false,
            to_party: false,
            marked_idle: false,
            aside: Vec::new(),
            plugins: Default::default(),
            eager: false,
            calm: 0,
            stood: None,
            tally: Default::default(),
            listed: None,
            wants_cart: None,
        }
    }

    pub fn send(&mut self, w: &Writer) {
        self.out.push(frame::Outgoing::new(w.0.clone(), COMPRESSION));
    }

    pub fn creative(&self) -> bool {
        self.mode == Mode::Creative
    }

    pub fn abilities(&mut self) {
        let creative = self.mode == Mode::Creative;
        let bits = self.mode.invulnerable() as u8 | (self.flying as u8) << 1 | ((self.mode.may_fly() || self.let_fly) as u8) << 2 | (creative as u8) << 3;
        let mut w = Writer::packet(play_out::PLAYER_ABILITIES);
        w.u8(bits).f32(self.speeds[1]).f32(self.speeds[0]);
        self.send(&w);
    }

    /// Text above the hotbar.
    pub fn hint(&mut self, text: Nbt) {
        let mut w = Writer::packet(play_out::SYSTEM_CHAT);
        text.write(&mut w);
        w.bool(true);
        self.send(&w);
    }

    /// Experience points beyond the last full level.
    pub fn points(&self) -> i32 {
        (self.xp_progress * self.next_level() as f32) as i32
    }

    pub fn tell(&mut self, text: Nbt) {
        let mut w = Writer::packet(play_out::SYSTEM_CHAT);
        text.write(&mut w);
        w.bool(false);
        self.send(&w);
    }

    /// Ends the connection, with one of the game's own messages as the reason.
    pub fn kick(&mut self, why: &str) {
        self.kick_with(Compound::new().with("translate", why).into());
    }

    pub fn kick_with(&mut self, why: Nbt) {
        let mut w = Writer::packet(play_out::DISCONNECT);
        why.write(&mut w);
        self.send(&w);
        self.gone = true;
    }

    /// The name in the player list, if it is more than just that.
    pub fn shown_name(&self) -> Option<Nbt> {
        self.marked_idle.then(|| Compound::new().with("text", format!("{} (away)", self.profile.name)).with("color", "gray").with("italic", true).into())
    }

    pub fn is_teleporting(&self) -> bool {
        self.teleport.is_some()
    }

    pub fn exhaust(&mut self, by: f32) {
        if !self.mode.invulnerable() {
            self.food.exhaustion = (self.food.exhaustion + by).min(40.0);
        }
    }

    /// Experience needed for the next level.
    pub fn next_level(&self) -> i32 {
        match self.xp_level {
            l if l >= 30 => 112 + (l - 30) * 9,
            l if l >= 15 => 37 + (l - 15) * 5,
            l => 7 + l * 2,
        }
    }

    /// Asks the client to show everything again, after a respawn.
    /// The client has thrown away its world.
    pub fn forget_world(&mut self) {
        self.sent.clear();
        self.waiting.clear();
        self.view = None;
        (self.loaded, self.load_wait) = (false, 60);
        self.dig = Dig::default();
        self.fishing = None;
    }

    pub fn forget_shown(&mut self) {
        self.shown_health = (-1.0, -1, false);
        self.shown_xp = -1;
        // Clients start with empty hands in a new world.
        self.own_menu.forget();
    }

    /// `keep`: whether the new body gets the old one's experience.
    pub fn resume_after_respawn(&mut self, keep: bool) {
        if !keep {
            (self.xp_level, self.xp_progress, self.xp_total, self.score) = (0, 0.0, 0, 0);
        }
        (self.loaded, self.load_wait) = (false, 60);
        self.food = Food::default();
        self.seen = Default::default();
        self.sleep = 0;
        self.omen_at = None;
        self.warnings = Default::default();
        self.dig = Dig::default();
        self.forget_shown();
    }

    /// How many chunks may be sent now, following the client's reported speed.
    pub fn chunk_budget(&mut self) -> usize {
        if self.batches_open >= self.max_open {
            return 0;
        }
        self.quota = (self.quota + self.per_tick).min(self.per_tick.max(1.0));
        self.quota as usize
    }

    /// Whether this player has a chunk, but not everything around it.
    pub fn has_edge(&self, c: ChunkPos) -> bool {
        self.sent.contains(&c) && !(-1..=1).all(|x| (-1..=1).all(|z| self.sent.contains(&ChunkPos::new(c.x + x, c.z + z))))
    }

    pub fn send_chunks(&mut self, chunks: Vec<(ChunkPos, frame::Outgoing)>) {
        if chunks.is_empty() {
            return;
        }
        self.batches_open += 1;
        self.quota -= chunks.len() as f32;
        self.send(&Writer::packet(play_out::CHUNK_BATCH_START));
        let mut end = Writer::packet(play_out::CHUNK_BATCH_FINISHED);
        end.varint(chunks.len() as i32);
        for (pos, bytes) in chunks {
            self.waiting.remove(&pos);
            self.sent.insert(pos);
            self.out.push(bytes);
        }
        self.send(&end);
    }
}

impl Entity {
    /// Like `player_mut`, for code that only ever runs for players.
    pub fn p(&mut self) -> &mut Player {
        match &mut self.body {
            Body::Player(p) => p,
            _ => unreachable!("only players get here"),
        }
    }

    pub fn creative(&self) -> bool {
        self.player().is_some_and(Player::creative)
    }

    /// Puts a player somewhere and waits for the client to agree.
    pub fn teleport(&mut self, to: V3, yaw: f32, pitch: f32) {
        self.move_to(to, (yaw, pitch), (yaw, pitch), 0);
    }

    /// Like `teleport`, but turning by `turn`. `keep` has the bits of `Relative` for what the client knows better.
    pub fn leap(&mut self, to: V3, turn: f32, keep: i32) {
        let (yaw, pitch) = (wrap_degrees(self.yaw + turn), self.pitch);
        self.move_to(to, (yaw, pitch), (if keep & 8 != 0 { turn } else { yaw }, if keep & 16 != 0 { 0.0 } else { pitch }), keep);
    }

    fn move_to(&mut self, to: V3, (yaw, pitch): (f32, f32), told: (f32, f32), keep: i32) {
        self.pos = to;
        self.old = to;
        self.vel = [0.0; 3];
        self.fall = 0.0;
        (self.yaw, self.pitch, self.head) = (yaw, pitch, yaw);
        self.sync_pos = true;
        self.moves.clear();
        let ticks = self.ticks;
        let Some(p) = self.player_mut() else {
            self.needs_sync = true;
            return;
        };
        p.teleport = Some(to);
        p.teleported_at = ticks;
        p.teleport_id = p.teleport_id.wrapping_add(1) & i32::MAX;
        let mut w = Writer::packet(play_out::PLAYER_POSITION);
        w.varint(p.teleport_id);
        to.iter().for_each(|c| _ = w.f64(*c));
        w.f64(0.0).f64(0.0).f64(0.0).f32(told.0).f32(told.1).i32(keep);
        p.send(&w);
    }

    /// `ServerPlayer.drop`: throws items away.
    pub fn drop_stack(&mut self, w: &mut World, s: Stack, randomly: bool, by_hand: bool) -> Option<i32> {
        if s.is_empty() {
            return None;
        }
        let at = [self.pos[0], self.pos[1] + self.eye as f64 - 0.3f32 as f64, self.pos[2]];
        const RAD: f32 = std::f32::consts::PI / 180.0;
        const TAU: f32 = std::f32::consts::TAU;
        let r = &mut self.rng;
        let v = if randomly {
            let pow = r.next_float() * 0.5;
            let dir = r.next_float() * TAU;
            [(-mth::sin(dir as f64) * pow) as f64, 0.2f32 as f64, (mth::cos(dir as f64) * pow) as f64]
        } else {
            let (sx, cx) = (mth::sin((self.pitch * RAD) as f64), mth::cos((self.pitch * RAD) as f64));
            let (sy, cy) = (mth::sin((self.yaw * RAD) as f64), mth::cos((self.yaw * RAD) as f64));
            let dir = r.next_float() * TAU;
            let pow = 0.02 * r.next_float();
            let up = (-sx * 0.3 + 0.1 + (r.next_float() - r.next_float()) * 0.1) as f64;
            [
                (-sy * cx * 0.3) as f64 + (dir as f64).cos() * pow as f64,
                up,
                (cy * cx * 0.3) as f64 + (dir as f64).sin() * pow as f64,
            ]
        };
        let thrower = by_hand.then_some(self.uuid);
        if by_hand {
            self.count(Stat::dropped(s.item), s.count);
            self.tick_off(custom_stat::DROP);
        }
        let id = w.drop_item(at, v, s, 40)?;
        if let Some(Body::Item(i)) = w.entities.get_mut(id).map(|e| &mut e.body) {
            i.thrower = thrower;
        }
        Some(id)
    }

    /// Gives an item to a player, or drops it if there is no room.
    pub fn give(&mut self, w: &mut World, mut s: Stack) {
        let creative = self.creative();
        self.p().inv.add(&mut s, creative);
        if !s.is_empty() {
            self.drop_stack(w, s, false, false);
        }
    }

    pub fn add_experience(&mut self, w: &mut World, mut n: i32) {
        if n > 0 && w.heeds(On::Experience) {
            match crate::plugins::ask(Some(self), w, Event { number: n as f64, ..crate::plugins::event(On::Experience) }) {
                Ok(ev) => n = ev.number as i32,
                Err(_) => return,
            }
        }
        let p = self.p();
        p.score += n;
        p.xp_progress += n as f32 / p.next_level() as f32;
        p.xp_total = (p.xp_total + n).max(0);
        while self.p().xp_progress < 0.0 {
            let p = self.p();
            let left = p.xp_progress * p.next_level() as f32;
            if p.xp_level > 0 {
                self.add_levels(w, -1);
                let p = self.p();
                p.xp_progress = 1.0 + left / p.next_level() as f32;
            } else {
                self.add_levels(w, -1);
                self.p().xp_progress = 0.0;
            }
        }
        while self.p().xp_progress >= 1.0 {
            let p = self.p();
            let left = (p.xp_progress - 1.0) * p.next_level() as f32;
            self.add_levels(w, 1);
            let p = self.p();
            p.xp_progress = left / p.next_level() as f32;
        }
    }

    pub fn add_levels(&mut self, w: &mut World, n: i32) {
        let ticks = self.ticks;
        let p = self.p();
        if n != 0 && rare::on(Rare::Level) {
            let ev = Event { number: p.xp_level as f64, screen: p.xp_level.saturating_add(n).max(0).to_string(), ..rare::some() };
            w.rarely(Some(&mut *self), Rare::Level, |_, _| ev);
        }
        let p = self.p();
        p.xp_level = p.xp_level.saturating_add(n);
        p.shown_xp = -1;
        if p.xp_level < 0 {
            (p.xp_level, p.xp_progress, p.xp_total) = (0, 0.0, 0);
        }
        if n > 0 && p.xp_level % 5 == 0 && p.level_up_at < ticks - 100 {
            p.level_up_at = ticks;
            let volume = if p.xp_level > 30 { 1.0 } else { p.xp_level as f32 / 30.0 };
            self.sound_for_all(w, sound::ENTITY_PLAYER_LEVELUP, volume * 0.75, 1.0);
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        let old = std::mem::replace(&mut self.p().mode, mode);
        if old != mode {
            self.p().mode_before = Some(old);
        }
        self.no_physics = mode == Mode::Spectator;
        self.flags.invisible = mode == Mode::Spectator;
        if mode != Mode::Spectator && self.p().camera.is_some() {
            self.look_back();
        }
        let p = self.p();
        p.flying = mode == Mode::Spectator || p.flying && (mode == Mode::Creative || p.let_fly);
        p.abilities();
        let mut w = Writer::packet(play_out::GAME_EVENT);
        w.u8(3).f32(mode as u8 as f32);
        p.send(&w);
        if let Some(l) = &mut self.living {
            l.stale = true;
        }
    }

    /// Back to one's own eyes.
    pub fn look_back(&mut self) {
        let id = self.id;
        self.teleport(self.pos, self.yaw, self.pitch);
        let p = self.p();
        p.camera = None;
        let mut w = Writer::packet(play_out::SET_CAMERA);
        w.varint(id);
        p.send(&w);
    }

    /// `ServerPlayer.setCamera`. Returns whether anything is different now.
    pub fn look_through(&mut self, w: &mut World, who: Option<i32>) -> bool {
        let who = who.filter(|i| *i != self.id);
        if self.p().camera == who {
            return false;
        }
        let Some(i) = who else {
            let old = self.p().camera;
            if !w.rare_ok(Some(&mut *self), Rare::Watch, |w, _| Event { target: rare::who(w, old), ..rare::some() }) {
                return false;
            }
            self.look_back();
            return true;
        };
        let old = self.p().camera;
        if !w.rare_ok(Some(&mut *self), Rare::Watch, |w, _| Event { target: rare::who(w, Some(i)), by: rare::who(w, old), number: 1.0, ..rare::some() }) {
            return false;
        }
        let Some((at, yaw, pitch)) = w.entities.get(i).map(|t| (t.pos, t.yaw, t.pitch)) else { return false };
        self.teleport(at, yaw, pitch);
        let p = self.p();
        p.camera = who;
        let mut w = Writer::packet(play_out::SET_CAMERA);
        w.varint(i);
        p.send(&w);
        true
    }

    /// Goes along with whom a spectator looks through, until that is gone or they crouch.
    fn go_along(&mut self, w: &mut World) {
        let Some(i) = self.p().camera else { return };
        match w.entities.get(i).filter(|t| !t.removed && !t.is_dead()).map(|t| (t.pos, t.yaw, t.pitch)) {
            Some((at, yaw, pitch)) => {
                (self.pos, self.old, self.yaw, self.pitch, self.head) = (at, at, yaw, pitch, yaw);
                if self.flags.sneaking {
                    self.look_through(w, None);
                }
            }
            None => _ = self.look_through(w, None),
        }
    }

    /// Whether a block is close enough to be used.
    pub fn reaches(&self, p: BlockPos, extra: f64) -> bool {
        let far = self.attr(attr::BLOCK_INTERACTION_RANGE) + extra;
        let c = p.corner();
        let b = [c[0], c[1], c[2], c[0] + 1.0, c[1] + 1.0, c[2] + 1.0];
        crate::geo::dist2_to(&b, self.eyes()) < far * far
    }

    /// `causeFoodExhaustion`, for reasons in the words of Paper.
    pub fn tire(&mut self, w: &mut World, mut by: f32, why: &str) {
        if rare::on(Rare::Hunger) && !self.p().mode.invulnerable() {
            match w.rare(Some(&mut *self), Rare::Hunger, Event { number: by as f64, screen: why.into(), ..rare::some() }) {
                Some(ev) => by = ev.number as f32,
                None => return,
            }
        }
        self.p().exhaust(by);
    }

    /// Shows others that the player swings an arm.
    pub fn swing(&mut self, w: &mut World, off_hand: bool, tell_self: bool) {
        let mut p = Writer::packet(play_out::SWING_ANIMATION);
        p.varint(self.id).varint(off_hand as i32).varint(1).varint(6);
        if tell_self { self.tell_all(w, p) } else { self.tell(w, p) }
    }

    /// Changes the pose and with it the size.
    pub fn set_pose(&mut self, p: Pose) {
        if self.pose != p {
            self.pose = p;
            (self.width, self.height, self.eye) = self.size(p);
        }
    }

    /// Width, height and eye height in a pose.
    pub fn size(&self, p: Pose) -> (f32, f32, f32) {
        let i = self.info();
        if self.living.is_none() {
            return (i.width, i.height, i.eye);
        }
        if self.kind != entity::PLAYER {
            if p == Pose::Sleeping {
                return (0.2, 0.2, 0.2);
            }
            if self.is_baby()
                && let Some([w, h, e]) = i.mob.as_ref().and_then(|m| m.baby)
            {
                return (w, h, e);
            }
            return (i.width, i.height, i.eye);
        }
        match p {
            Pose::Sleeping => (0.2, 0.2, 0.2),
            Pose::FallFlying | Pose::Swimming | Pose::SpinAttack => (0.6, 0.6, 0.4),
            Pose::Crouching => (0.6, 1.5, 1.27),
            Pose::Dying => (0.2, 0.2, 1.62),
            _ => (0.6, 1.8, 1.62),
        }
    }

    fn fits(&self, w: &World, p: Pose) -> bool {
        let (width, height, _) = self.size(p);
        let r = (width / 2.0) as f64;
        let [x, y, z] = self.pos;
        let b = grow([x - r, y, z - r, x + r, y + height as f64, z + r], -1e-7);
        w.is_free(&b, Mover3::of(self), self.id)
    }

    fn update_pose(&mut self, w: &World) {
        if !self.fits(w, Pose::Swimming) {
            return;
        }
        let flying = self.player().is_some_and(|p| p.flying);
        let want = if self.living.as_ref().is_some_and(|l| l.sleeping.is_some()) {
            Pose::Sleeping
        } else if self.flags.swimming {
            Pose::Swimming
        } else if self.flags.gliding {
            Pose::FallFlying
        } else if self.flags.sneaking && !flying {
            Pose::Crouching
        } else {
            Pose::Standing
        };
        let now = if self.is_spectator() || self.vehicle.is_some() || self.fits(w, want) {
            want
        } else if self.fits(w, Pose::Crouching) {
            Pose::Crouching
        } else {
            Pose::Swimming
        };
        self.set_pose(now);
    }

    pub fn update_swimming(&mut self, w: &World) {
        let flying = self.player().is_some_and(|p| p.flying);
        let wet = self.in_water() && self.vehicle.is_none() && self.flags.sprinting && !flying;
        self.flags.swimming =
            wet && if self.flags.swimming { true } else { self.water.eyes && w.get(self.block()).is_water() };
    }
}

/// `ServerPlayer.tick`: runs with the other entities.
/// `LodestoneTracker.tick`: a compass loses its way once its lodestone is gone.
fn forget_lodestones(e: &mut Entity, w: &World) {
    use crate::item::Value;
    use vs_data::ids::{block, component, item};
    for s in &mut e.p().inv.slots {
        if !s.is(item::COMPASS) {
            continue;
        }
        let Some(Value::Raw(b)) = s.get(component::LODESTONE_TRACKER) else { continue };
        let mut r = Reader::new(b);
        let mut to = || {
            r.bool().ok()?.then_some(())?;
            let d = Dimension::named(r.str(100).ok()?)?;
            Some((d, r.pos().ok()?, r.bool().ok()?))
        };
        let Some((d, (x, y, z), true)) = to() else { continue };
        let p = BlockPos::new(x, y, z);
        if d == w.env.dimension && w.chunks.contains_key(&p.chunk()) && !(w.inside(y) && w.get(p).is(block::LODESTONE)) {
            s.set(component::LODESTONE_TRACKER, Value::Raw(vec![0, 1].into()));
        }
    }
}

pub fn tick(e: &mut Entity, w: &mut World) {
    if !e.p().loaded && !e.is_dead() {
        let p = e.p();
        p.load_wait = p.load_wait.saturating_sub(1);
        p.loaded = p.load_wait == 0;
    }
    if e.on_ground && e.pos[1] > w.low() as f64 && !e.in_lava() {
        e.p().stood = Some((w.env.dimension, e.pos));
    }
    let p = e.p();
    p.grace = (p.grace - 1).max(0);
    if w.env.history && crate::dig::is_digging(e) {
        w.hand = Some(crate::journal::Hand::of(e.p()));
    }
    crate::dig::tick(e, w);
    w.hand = None;
    menu::tick(e, w);
    crate::book::tick(e, w);
    crate::advance::tick(e, w);
}

/// Who stays on the death screen leaves the world after a second: nobody sees the body any more, and what is around it
/// goes to sleep if nobody else is near.
fn lie(e: &mut Entity, w: &mut World) {
    let Some(l) = &mut e.living else { return };
    l.death_time += 1;
    if l.death_time >= 20 {
        e.event_all(w, 60);
        w.dismount(e);
        e.away = true;
        w.stop_tracking(e);
    }
}

/// Tells plugins which slots have something else than a tick ago.
#[cold]
fn tell_slots(e: &mut Entity, w: &mut World) {
    let p = e.p();
    let old = std::mem::replace(&mut p.slots_told, p.inv.slots.to_vec());
    let news: Vec<_> = old.iter().zip(&p.slots_told).enumerate().filter(|(_, (a, b))| a != b).map(|(i, (a, b))| (i, rare::pack(&[a.clone(), b.clone()]))).collect();
    for (i, data) in news {
        w.rarely(Some(&mut *e), Rare::Slot, |_, _| Event { number: i as f64, data, ..rare::some() });
    }
}

/// `ServerPlayer.doTick`: runs after everything else, like Mojang's connections.
pub fn late_tick(e: &mut Entity, w: &mut World) {
    if rare::on(Rare::Slot) {
        tell_slots(e, w);
    }
    for (s, n) in std::mem::take(&mut e.p().counts.told) {
        let now = e.p().counts.value(s);
        w.rarely(Some(&mut *e), Rare::Count, |_, _| Event { list: vec![s.name()], number: (now - n) as f64, screen: now.to_string(), ..rare::some() });
    }
    let ticks = e.ticks;
    let pos = e.pos;
    let p = e.p();
    if p.ack >= 0 {
        let mut a = Writer::packet(play_out::BLOCK_CHANGED_ACK);
        a.varint(p.ack);
        p.ack = -1;
        p.send(&a);
    }
    p.first_good = pos;
    p.last_good = pos;
    let teleports = p.teleport_id;
    p.moves = 0;
    if !std::mem::take(&mut p.moved_now) {
        p.known_move = [0.0; 3];
    }
    p.xp_delay = (p.xp_delay - 1).max(0);
    let spectator = p.mode == Mode::Spectator;
    p.cooldowns.retain(|c| c.1 > ticks);
    e.no_physics = spectator;
    if spectator || e.vehicle.is_some() {
        e.on_ground = false;
    }
    let sleeping = e.living.as_ref().is_some_and(|l| l.sleeping.is_some());
    let (dead, sneaks) = (e.is_dead(), e.flags.sneaking);
    let p = e.p();
    for (n, on) in [
        (custom_stat::PLAY_TIME, true),
        (custom_stat::TOTAL_WORLD_TIME, true),
        (custom_stat::TIME_SINCE_DEATH, !dead),
        (custom_stat::SNEAK_TIME, sneaks),
        (custom_stat::TIME_SINCE_REST, !sleeping),
    ] {
        if on {
            p.counts.add(Stat::general(n), 1);
        }
    }
    p.warnings.tick();
    crate::score::look(e, w);
    tell_mount(e, w);
    let p = e.p();
    let fresh_sleep = p.sleep == 99;
    if sleeping {
        p.sleep = (p.sleep + 1).min(100);
        if p.sleep == 100 && fresh_sleep && !w.rare_ok(Some(&mut *e), Rare::DeepSleep, |_, _| rare::some()) {
            e.p().sleep = i32::MIN;
        }
    } else if p.sleep > 0 {
        p.sleep = if p.sleep + 1 >= 110 { 0 } else { p.sleep + 1 };
    }
    if sleeping && !w.env.is_dark() && w.env.thunder <= 0.9 {
        e.wake(w);
    }
    e.old = e.pos;
    e.leave_souls(w);
    e.base_tick(w);
    e.tick_living(w);
    if e.is_dead() && !e.away {
        lie(e, w);
    }
    if !e.is_dead() {
        crate::interact::tick_using(e, w);
        e.check_gear(w);
        regenerate(e, w);
        if e.p().flying && e.vehicle.is_none() {
            e.fall = 0.0;
        }
        for a in 0..3 {
            if e.vel[a].abs() < 0.003 {
                e.vel[a] = 0.0;
            }
            e.vel[a] *= 0.98;
        }
        if e.effect(vs_data::ids::effect::SLOW_FALLING).is_some() || e.effect(vs_data::ids::effect::LEVITATION).is_some() {
            e.fall = 0.0;
        }
        glide(e, w);
        if !spectator && !sleeping && e.vehicle.is_none() {
            let flying = e.p().flying;
            e.drift_along(w, flying);
        }
        crate::entity::ai::habits::shoulders(e, w);
        e.touch_blocks(w);
        e.tick_frost(w);
        e.push_others(w);
        e.head = e.yaw;
        if !spectator {
            touch_others(e, w);
        }
    } else {
        e.check_gear(w);
    }
    if e.vehicle.is_none() && e.p().teleport_id == teleports {
        e.pos = pos;
    }
    e.go_along(w);
    let held = e.gear(Gear::Hand).clone();
    let p = e.p();
    p.charge += 1;
    if held != p.last_held {
        if held.item != p.last_held.item || held.is_empty() != p.last_held.is_empty() {
            p.charge = 0;
        }
        p.last_held = held;
    }
    if !e.water.eyes && e.gear(Gear::Head).is(vs_data::ids::item::TURTLE_HELMET) {
        rare::because("turtle_helmet", || e.add_effect(w, vs_data::ids::effect::WATER_BREATHING, 200, 0));
    }
    if !e.is_dead() {
        e.update_pose(w);
        digest(e, w);
    }
    crate::maps::tick(e, w);
    forget_lodestones(e, w);
    let health = e.living.as_ref().map_or(0.0, |l| l.health);
    let p = e.p();
    let now = (health, p.food.level, p.food.saturation == 0.0);
    if now != p.shown_health {
        p.shown_health = now;
        let mut s = Writer::packet(play_out::SET_HEALTH);
        s.f32(health).varint(p.food.level).f32(p.food.saturation);
        p.send(&s);
    }
    if p.appleskin.is_some() && w.env.appleskin {
        crate::dashboard::feed_appleskin(p, w.env.rules.natural_regeneration);
    }
    if p.xp_total != p.shown_xp {
        p.shown_xp = p.xp_total;
        let mut s = Writer::packet(play_out::SET_EXPERIENCE);
        s.f32(p.xp_progress).varint(p.xp_level).varint(p.xp_total);
        p.send(&s);
    }
}

/// `updateFallFlying`: wings wear out and stop on the ground.
fn glide(e: &mut Entity, w: &mut World) {
    if !e.flags.gliding {
        return;
    }
    if !can_glide(e) {
        e.flags.gliding = false;
        return;
    }
    if e.ticks % 20 == 0 {
        e.wear_down(w, Gear::Chest, 1);
    }
    if e.ticks % 10 == 0 {
        w.notice_at(vs_data::ids::game_event::ELYTRA_GLIDE, e.pos, e, None);
    }
    if e.vel[1] > -0.5 && e.fall > 1.0 {
        e.fall = 1.0;
    }
}

pub fn can_glide(e: &Entity) -> bool {
    let c = e.gear(Gear::Chest);
    let wings = !c.is_empty() && !c.info().components["minecraft:glider"].is_null() && c.damage() < c.max_damage() - 1;
    wings && !e.on_ground && e.vehicle.is_none() && e.effect(vs_data::ids::effect::LEVITATION).is_none() && !e.in_water()
}

/// Healing and filling up in peaceful worlds.
fn regenerate(e: &mut Entity, w: &mut World) {
    if w.env.difficulty != 0 || !w.env.rules.natural_regeneration {
        return;
    }
    let t = e.ticks;
    if t % 20 == 0 {
        e.recover(w, 1.0, "peaceful");
        let f = &mut e.p().food;
        if f.saturation < 20.0 {
            f.saturation += 1.0;
        }
    }
    let f = &mut e.p().food;
    if t % 10 == 0 && f.level < 20 {
        f.level += 1;
    }
}

/// `FoodData.tick`.
fn digest(e: &mut Entity, w: &mut World) {
    let hard = w.env.difficulty;
    let health = e.living.as_ref().map_or(0.0, |l| l.health);
    let hurt = health > 0.0 && health < e.attr(attr::MAX_HEALTH) as f32;
    let regen = w.env.rules.natural_regeneration;
    let f = &mut e.p().food;
    if f.exhaustion > 4.0 {
        f.exhaustion -= 4.0;
        if f.saturation > 0.0 {
            f.saturation = (f.saturation - 1.0).max(0.0);
        } else if hard != 0 {
            f.level = (f.level - 1).max(0);
            if w.heeds(On::Hunger) {
                let now = f.level;
                let ev = Event { number: now as f64, ..crate::plugins::event(On::Hunger) };
                if crate::plugins::ask(Some(e), w, ev).is_err() {
                    e.p().food.level = now + 1;
                }
            }
        }
    }
    let paces = e.p().paces;
    let f = &mut e.p().food;
    let (wait, heal, cost) = if regen && f.saturation > 0.0 && hurt && f.level >= 20 {
        let s = f.saturation.min(6.0);
        (paces[0], s / 6.0, s)
    } else if regen && f.level >= 18 && hurt {
        (paces[1], 1.0, 6.0)
    } else if f.level <= 0 {
        (paces[2], 0.0, 0.0)
    } else {
        f.timer = 0;
        return;
    };
    f.timer += 1;
    if f.timer < wait {
        return;
    }
    f.timer = 0;
    if heal > 0.0 {
        f.exhaustion = (f.exhaustion + cost).min(40.0);
        e.recover(w, heal, "food");
    } else if health > 10.0 || hard == 3 || health > 1.0 && hard == 2 {
        e.hurt(w, Harm::plain(damage::STARVE), 1.0);
    }
}

/// Picks up what lies around.
fn touch_others(e: &mut Entity, w: &mut World) {
    let id = e.id;
    let mut area = inflate(e.aabb(), [1.0, 0.5, 1.0]);
    if let Some(v) = e.vehicle.and_then(|v| w.entities.get(v)) {
        let (a, b) = (e.aabb(), v.aabb());
        let both: Aabb = std::array::from_fn(|i| if i < 3 { a[i].min(b[i]) } else { a[i].max(b[i]) });
        area = inflate(both, [1.0, 0.0, 1.0]);
    }
    let near = w.entities.find(&area, |o| o.id != id && !o.removed && !matches!(o.body, Body::Plain));
    let mut orbs = Vec::new();
    for o in near {
        let Some(other) = w.entities.get(o) else { continue };
        match &other.body {
            Body::Xp(_) => orbs.push(o),
            Body::Item(_) => pick_up_item(e, w, o),
            Body::Shot(_) => crate::entity::shot::picked_up(e, w, o),
            Body::Mob(_) if crate::entity::ai::sulfur::full(other) => _ = w.with_entity(o, |w, c| crate::entity::ai::sulfur::pushed(c, w, e)),
            _ => {}
        }
    }
    if !orbs.is_empty() {
        let i = e.rng.next_int_bounded(orbs.len() as i32) as usize;
        pick_up_orb(e, w, orbs[i]);
    }
}

pub fn take_packet(what: i32, who: i32, n: i32) -> Writer {
    let mut w = Writer::packet(play_out::TAKE_ITEM_ENTITY);
    w.varint(what).varint(who).varint(n);
    w
}

fn pick_up_item(e: &mut Entity, w: &mut World, id: i32) {
    let me = e.uuid;
    let creative = e.creative();
    let Some(Body::Item(i)) = w.entities.get_mut(id).map(|o| &mut o.body) else { return };
    if i.delay != 0 || i.owner.is_some_and(|o| o != me) {
        return;
    }
    if w.heeds(On::PickUp) {
        // Lying on it, they would hear it every tick, so this one says nothing.
        let item = w.entities.get(id).and_then(|o| if let Body::Item(i) = &o.body { crate::plugins::an_item(&i.stack) } else { None });
        if crate::plugins::ask(Some(e), w, Event { item, target: w.entities.get(id).map(crate::plugins::being), ..crate::plugins::event(On::PickUp) }).is_err() {
            return;
        }
    }
    let Some(Body::Item(i)) = w.entities.get_mut(id).map(|o| &mut o.body) else { return };
    let (before, from, what) = (i.stack.count, i.thrower, i.stack.item);
    let took = e.p().inv.add(&mut i.stack, creative);
    let left = i.stack.count;
    if !took {
        return;
    }
    e.count(Stat::picked_up(what), before);
    if let Some(o) = from.and_then(|u| w.entities.by_uuid(u)).and_then(|o| w.entities.get(o)) {
        let s = crate::advance::Snap::of(o);
        w.feat(e.id, crate::advance::Feat::Got(s));
    }
    let packet = take_packet(id, e.id, before - left);
    if let Some(o) = w.entities.get(id) {
        let seen = o.seen_by.clone();
        w.shouts.push(crate::world::Shout { to: crate::world::To::These(seen), packet });
    }
    if left <= 0 {
        w.remove_later(id);
    }
}

fn pick_up_orb(e: &mut Entity, w: &mut World, id: i32) {
    if e.p().xp_delay != 0 {
        return;
    }
    if rare::on(Rare::PickOrb) {
        let Some(ev) = w.entities.get(id).map(rare::about) else { return };
        if w.rare(Some(&mut *e), Rare::PickOrb, ev).is_none() {
            return;
        }
    }
    let Some(o) = w.entities.get_mut(id) else { return };
    let seen = o.seen_by.clone();
    let Body::Xp(orb) = &mut o.body else { return };
    let value = orb.value;
    orb.count -= 1;
    let done = orb.count <= 0;
    let mut wait = 2;
    if rare::on(Rare::OrbWait) {
        wait = w.rare(Some(&mut *e), Rare::OrbWait, Event { number: 2.0, ..rare::some() }).map_or(2, |ev| ev.number as i32);
    }
    e.p().xp_delay = wait;
    w.shouts.push(crate::world::Shout { to: crate::world::To::These(seen), packet: take_packet(id, e.id, 1) });
    let left = mend(e, w, value);
    if left > 0 {
        e.add_experience(w, left);
    }
    if done {
        w.remove_later(id);
    }
}

/// Mending: experience repairs a random damaged item that is worn or held.
fn mend(e: &mut Entity, w: &mut World, value: i32) -> i32 {
    let id = crate::entity::living::ENCHANTS.mending;
    let damaged = |g: &Gear| e.gear(*g).enchantment(Some(id)) > 0 && e.gear(*g).damage() > 0;
    let all: Vec<Gear> = Gear::ALL.into_iter().filter(damaged).collect();
    if all.is_empty() {
        return value;
    }
    let g = all[e.rng.next_int_bounded(all.len() as i32) as usize];
    let mut fix = (value * 2).min(e.gear(g).damage());
    if rare::on(Rare::Mend) {
        let ev = rare::with_item(Event { number: fix as f64, ..rare::some() }, e.gear(g));
        let Some(ev) = w.rare(Some(e), Rare::Mend, ev) else { return value };
        fix = (ev.number as i32).clamp(0, e.gear(g).damage());
    }
    let Some(s) = e.gear_mut(g) else { return value };
    s.set_damage(s.damage() - fix);
    let left = value - fix * value / (value * 2);
    if left > 0 && fix > 0 { mend(e, w, left) } else { 0 }
}

// ---- packets ----

/// Handles one packet from the client.
pub fn packet(e: &mut Entity, w: &mut World, id: i32, r: &mut Reader) -> Result<()> {
    if e.p().gone {
        return Ok(());
    }
    use play_in::*;
    // Being pushed around moves players as well, looking around does not happen by itself.
    if matches!(id, MOVE_PLAYER_ROT | MOVE_PLAYER_POS_ROT | PLAYER_INPUT | PLAYER_COMMAND | PLAYER_ACTION | USE_ITEM_ON | USE_ITEM | ATTACK | INTERACT | PUNCH | CHAT | CHAT_COMMAND | CHAT_COMMAND_SIGNED | CONTAINER_CLICK | SET_CARRIED_ITEM) {
        let now = w.env.now;
        e.p().touched = now;
    }
    match id {
        play_in::ACCEPT_TELEPORTATION => {
            let number = r.varint()?;
            let pos = [r.f64()?, r.f64()?, r.f64()?];
            let look = (r.f32()?, r.f32()?);
            let p = e.p();
            if number == p.teleport_id && p.teleport.take().is_some() {
                e.pos = if len2(sub(pos, e.pos)) < 1.0 { pos } else { e.pos };
                (e.yaw, e.pitch) = (wrap_degrees(look.0), wrap_degrees(look.1).clamp(-90.0, 90.0));
                let now = e.pos;
                let p = e.p();
                (p.first_good, p.last_good) = (now, now);
            }
        }
        play_in::MOVE_PLAYER_POS => {
            let pos = [r.f64()?, r.f64()?, r.f64()?];
            if one_step(e) {
                moved(e, w, Some(pos), None, r.u8()?);
            }
        }
        play_in::MOVE_PLAYER_POS_ROT => {
            let pos = [r.f64()?, r.f64()?, r.f64()?];
            let look = (r.f32()?, r.f32()?);
            if one_step(e) {
                moved(e, w, Some(pos), Some(look), r.u8()?);
            }
        }
        play_in::CLIENT_TICK_END => e.p().stepped = false,
        play_in::MOVE_PLAYER_ROT => {
            let look = (r.f32()?, r.f32()?);
            moved(e, w, None, Some(look), r.u8()?);
        }
        play_in::MOVE_PLAYER_STATUS_ONLY => moved(e, w, None, None, r.u8()?),
        play_in::PLAYER_LOADED => {
            e.p().loaded = true;
            client(e, w, "loaded", String::new());
        }
        play_in::RESOURCE_PACK => {
            r.uuid()?;
            let how = ["loaded", "declined", "failed", "accepted", "downloaded", "bad address", "not reloaded", "discarded"].get(r.varint()? as usize).copied().unwrap_or_default();
            client(e, w, "pack", how.into());
        }
        play_in::CHUNK_BATCH_RECEIVED => {
            let wanted = r.f32()?;
            let p = e.p();
            p.batches_open = (p.batches_open - 1).max(0);
            p.per_tick = if wanted.is_nan() { 0.01 } else { wanted.clamp(0.01, 64.0) };
            if p.batches_open == 0 {
                p.quota = 1.0;
            }
            p.max_open = 10;
        }
        play_in::CLIENT_INFORMATION => {
            let s = Settings { address: std::mem::take(&mut e.p().settings.address), ..Settings::read(r)? };
            let language = s.language.clone();
            e.p().settings = s;
            client(e, w, "settings", language);
        }
        play_in::CLIENT_COMMAND => match r.varint()? {
            0 if e.is_dead() || e.p().credits => e.p().wants_respawn = true,
            1 => {
                let p = e.p();
                let all = p.counts.answer();
                p.send(&all);
            }
            _ => {}
        }
        play_in::CUSTOM_PAYLOAD => {
            let channel = r.str(32767)?;
            if w.heeds(On::Message) {
                let ev = Event { text: channel.into(), data: r.remaining().to_vec(), ..crate::plugins::event(On::Message) };
                crate::plugins::tell(Some(e), w, ev);
            }
            match channel {
                crate::claims::maps::CHANNEL => {
                    if e.p().said.len() < 64 && r.remaining().len() <= 256 {
                        e.p().said.push(Said::Map(r.remaining().to_vec()));
                    }
                }
                menu::SORT => menu::sort(e, w, r)?,
                menu::STOW => menu::stow(e, w, r)?,
                // Fabric lists what the client's mods want to hear.
                "minecraft:register" if r.remaining().split(|b| *b == 0).any(|c| c == b"appleskin:saturation") => {
                    e.p().appleskin = Some((f32::NAN, f32::NAN, true));
                }
                _ => {}
            }
        }
        play_in::CUSTOM_CLICK_ACTION => {
            let id = r.str(32767)?;
            if w.heeds(On::Client) {
                let data = r.remaining().to_vec();
                crate::plugins::tell(Some(e), w, Event { text: "click".into(), list: vec![id.into()], data, ..crate::plugins::event(On::Client) });
            }
            let p = e.p();
            if p.said.len() >= 64 {
                return Ok(());
            }
            if id.starts_with(crate::places::GO) || id == crate::places::NAME || id == crate::places::RENAME {
                let id = id.to_owned();
                r.count(65536)?;
                let form = if let Ok(Some(Nbt::Compound(c))) = Nbt::read(r) { Some(c) } else { None };
                p.said.push(Said::Button(id, form));
                return Ok(());
            }
            if !p.operator {
                return Ok(());
            }
            match id {
                crate::dashboard::SAVE => {
                    r.count(65536)?;
                    if let Ok(Some(Nbt::Compound(form))) = Nbt::read(r) {
                        p.said.push(Said::Form(form));
                    }
                }
                _ if let Some(page) = id.strip_prefix(crate::dashboard::PAGE) => p.said.push(Said::Command(format!("dashboard {page}").trim_end().into())),
                _ => {}
            }
        }
        play_in::CHAT => {
            let text = r.str(256)?.to_owned();
            e.p().said.push(Said::Chat(text));
        }
        play_in::CHAT_COMMAND | play_in::CHAT_COMMAND_SIGNED => {
            let text = r.str(32767)?.to_owned();
            e.p().said.push(Said::Command(text));
        }
        play_in::PLAYER_INPUT
        | play_in::PLAYER_COMMAND
        | play_in::PLAYER_ACTION
        | play_in::USE_ITEM_ON
        | play_in::USE_ITEM
        | play_in::ATTACK
        | play_in::INTERACT
            if !e.p().loaded => {}
        play_in::PLAYER_INPUT => {
            let bits = r.u8()?;
            if bits != e.p().keys {
                w.rarely(Some(&mut *e), Rare::Keys, |_, _| Event { number: bits as f64, ..rare::some() });
            }
            e.p().keys = bits;
            let was = std::mem::replace(&mut e.flags.sneaking, bits & 32 != 0);
            if was != e.flags.sneaking {
                let now = e.flags.sneaking as i32 as f64;
                crate::plugins::note(e, w, On::Sneak, "", now);
            }
            if let Some(l) = &mut e.living {
                let axis = |a: u8, b: u8| (bits & a != 0) as i32 as f64 - (bits & b != 0) as i32 as f64;
                l.input = [axis(4, 8), 0.0, axis(1, 2)];
                l.jumping = bits & 16 != 0;
            }
        }
        play_in::PLAYER_COMMAND => {
            r.varint()?;
            match r.varint()? {
                0 => {
                    if e.living.as_ref().is_some_and(|l| l.sleeping.is_some()) {
                        e.wake(w);
                    }
                }
                1 => sprint(e, w, true),
                2 => sprint(e, w, false),
                3 if r.varint()? > 0 => {
                    if let Some(v) = e.vehicle {
                        let me = e.id;
                        w.with_entity(v, |w, t| {
                            if t.riders.first() == Some(&me) && !t.gear(Gear::Saddle).is_empty() {
                                crate::entity::ai::jumps(t, w);
                            }
                        });
                    }
                }
                // Riding, the inventory key opens the screen of the animal or boat.
                5 => {
                    let v = e.vehicle.filter(|v| w.entities.get(*v).is_some_and(|t| crate::entity::mob::has_screen(t) || t.is_boat() && w.holder_size(crate::blocks::container::Holder::Cart(*v)) > 0));
                    if v.is_some() {
                        e.p().wants_cart = v;
                    }
                }
                6 => {
                    let on = !e.flags.gliding && can_glide(e);
                    e.glide(w, on);
                }
                _ => {}
            }
        }
        play_in::PLAYER_ABILITIES => {
            let bits = r.u8()?;
            let flies = bits & 2 != 0 && (e.p().mode.may_fly() || e.p().let_fly);
            if flies != e.p().flying && !may_mode(e, w, if flies { "fly" } else { "land" }) {
                e.p().abilities();
            } else {
                e.p().flying = flies;
            }
        }
        play_in::PUNCH => {
            e.p().charge = 0;
            e.swing(w, false, false);
            if !e.p().dig.active {
                crate::plugins::note(e, w, On::Swing, "", 0.0);
            }
        }
        play_in::SET_CARRIED_ITEM => {
            let slot = r.i16()?;
            if (0..9).contains(&slot) {
                let p = e.p();
                let changed = p.inv.selected != slot as usize;
                p.inv.selected = slot as usize;
                if changed && e.living.as_ref().and_then(|l| l.using.as_ref()).is_some_and(|u| !u.off_hand) {
                    crate::interact::stop_using(e);
                }
                if changed {
                    crate::plugins::note(e, w, On::Held, "", slot as f64);
                }
            }
        }
        play_in::PLAYER_ACTION => crate::dig::action(e, w, r)?,
        play_in::USE_ITEM_ON => crate::interact::use_on(e, w, r)?,
        play_in::USE_ITEM => crate::interact::use_item(e, w, r)?,
        play_in::ATTACK => {
            let id = r.varint()?;
            if rare::on(Rare::Strange) && w.entities.get(id).is_none() && w.entities.dragon_part(id).is_none() && id != e.id {
                w.rarely(Some(&mut *e), Rare::Strange, |_, _| Event { number: id as f64, list: vec!["attack".into()], ..rare::some() });
            }
            crate::combat::attack(e, w, id);
        }
        play_in::INTERACT => crate::interact::use_entity(e, w, r)?,
        play_in::PICK_ITEM_FROM_BLOCK => {
            let (x, y, z) = r.pos()?;
            r.bool()?;
            crate::interact::pick_block(e, w, BlockPos::new(x, y, z));
        }
        play_in::KEEP_ALIVE => {
            let number = r.i64()?;
            let now = w.env.now;
            let p = e.p();
            if let Some((sent, since)) = p.keep_alive
                && sent == number
            {
                p.latency = (p.latency * 3 + (now - since) as i32) / 4;
                p.keep_alive = None;
            }
        }
        play_in::COMMAND_SUGGESTION => {
            let (n, line) = (r.varint()?, r.str(32500)?.to_owned());
            if crate::syntax::asks_plugins(&line, e.p().operator) && e.p().said.len() < 64 {
                e.p().said.push(Said::Complete(n, line));
                return Ok(());
            }
            if e.p().operator {
                let answer = crate::syntax::suggest(w, e.id, n, &line);
                e.p().send(&answer);
            }
        }
        play_in::CHANGE_DIFFICULTY => {
            let n = r.varint()?;
            if let Some(d) = ["peaceful", "easy", "normal", "hard"].get(n as usize) {
                e.p().said.push(Said::Command(format!("difficulty {d}")));
            }
        }
        play_in::RECIPE_BOOK_CHANGE_SETTINGS => e.p().book.change_looks(r)?,
        play_in::SEEN_ADVANCEMENTS => crate::advance::seen(e, r)?,
        play_in::RECIPE_BOOK_SEEN_RECIPE => {
            let n = r.varint()?;
            e.p().book.looked_at(n);
        }
        play_in::PING_REQUEST => {
            let mut o = Writer::packet(play_out::PONG_RESPONSE);
            o.i64(r.i64()?);
            e.p().send(&o);
        }
        play_in::CHANGE_GAME_MODE => {
            let mode = r.varint()?;
            let mode = Mode::from_id(mode).unwrap_or(Mode::Survival);
            if e.p().operator && may_mode(e, w, mode.name()) {
                e.set_mode(mode);
                let info = crate::game::player_info(e.player().into_iter());
                w.shouts.push(crate::world::Shout { to: crate::world::To::All, packet: info });
            }
        }
        play_in::TELEPORT_TO_ENTITY => {
            let who = r.uuid()?;
            if e.is_spectator()
                && let Some(to) = w.is_abroad(|_, u| u == who)
            {
                let me = e.id;
                w.errand(move |w| {
                    let to = w.entities.get(to).map(|o| (o.pos, o.yaw, o.pitch));
                    w.with_entity(me, |_, e| to.into_iter().for_each(|(at, yaw, pitch)| e.teleport(at, yaw, pitch)));
                });
            }
            let to = w.entities.players.iter().filter_map(|i| w.entities.get(*i)).find(|o| o.uuid == who).map(|o| (o.pos, o.yaw, o.pitch));
            if let Some((at, yaw, pitch)) = to
                && e.is_spectator()
            {
                e.teleport(at, yaw, pitch);
            }
        }
        _ => menu::packet(e, w, id, r)?,
    }
    Ok(())
}

fn sprint(e: &mut Entity, w: &mut World, on: bool) {
    if e.flags.sprinting != on && w.rare_ok(Some(&mut *e), Rare::Sprint, |_, _| Event { number: on as i32 as f64, ..rare::some() }) {
        set_sprinting(e, on);
    }
}

fn set_sprinting(e: &mut Entity, on: bool) {
    if e.flags.sprinting != on {
        e.flags.sprinting = on;
        if let Some(l) = &mut e.living {
            l.shown_attrs = false;
        }
    }
}

/// A client says once per tick of its own where it is. Whoever says it more often has to leave, as in Vanilla.
fn one_step(e: &mut Entity) -> bool {
    let p = e.p();
    if std::mem::replace(&mut p.stepped, true) {
        crate::note!("{} sent several positions at once and had to leave", p.profile.name);
        p.kick("multiplayer.disconnect.invalid_player_movement");
    }
    !p.gone
}

/// `handleMovePlayer`.
/// Whether a plugin lets somebody go where they cannot.
fn lets(e: &mut Entity, w: &mut World, why: &str, to: V3) -> bool {
    rare::on(Rare::FailMove) && {
        let ev = Event { screen: why.into(), to: Some(rare::spot(w, to)), ..rare::some() };
        w.rare(Some(e), Rare::FailMove, ev).is_some_and(|ev| ev.number != 0.0)
    }
}

fn moved(e: &mut Entity, w: &mut World, pos: Option<V3>, look: Option<(f32, f32)>, bits: u8) {
    let finite = pos.is_none_or(|p| p.iter().all(|c| c.is_finite())) && look.is_none_or(|(a, b)| a.is_finite() && b.is_finite());
    if !finite {
        e.p().gone = true;
        return;
    }
    if !e.p().loaded || e.is_dead() || e.away {
        return;
    }
    let (yaw, pitch) = look.map_or((e.yaw, e.pitch), |(y, p)| (wrap_degrees(y), wrap_degrees(p).clamp(-90.0, 90.0)));
    let ticks = e.ticks;
    let p = e.p();
    if let Some(to) = p.teleport {
        let late = ticks - p.teleported_at > 20;
        (e.yaw, e.pitch) = (yaw, pitch);
        if late {
            e.teleport(to, yaw, pitch);
        }
        return;
    }
    let on_ground = bits & 1 != 0;
    if e.vehicle.is_some() {
        (e.yaw, e.pitch) = (yaw, pitch);
        return;
    }
    let to = pos.map_or(e.pos, |p| [p[0].clamp(-3e7, 3e7), p[1].clamp(-2e7, 2e7), p[2].clamp(-3e7, 3e7)]);
    let start = e.pos;
    let expected = len2(e.vel);
    let p = e.p();
    let far = len2(sub(to, p.first_good));
    let by = sub(to, p.last_good);
    if e.living.as_ref().is_some_and(|l| l.sleeping.is_some()) {
        if far > 1.0 {
            e.teleport(start, yaw, pitch);
        }
        return;
    }
    let gliding = e.flags.gliding;
    let p = e.p();
    p.moves += 1;
    let n = if p.moves > 5 { 1 } else { p.moves };
    if far - expected > (if gliding { 300.0 } else { 100.0 }) * n as f64 && !lets(e, w, "moved_too_quickly", to) {
        let (yaw, pitch) = (e.yaw, e.pitch);
        e.teleport(start, yaw, pitch);
        return;
    }
    let old_box = e.aabb();
    let up = by[1] > 0.0;
    if e.on_ground && !on_ground && up {
        if !w.rare_ok(Some(&mut *e), Rare::Jump, |w, _| Event { to: Some(rare::spot(w, to)), ..rare::some() }) {
            e.teleport(start, yaw, pitch);
            return;
        }
        e.jump(w);
        e.tick_off(custom_stat::JUMP);
        let (tired, why) = if e.flags.sprinting { (0.2, "JUMP_SPRINT") } else { (0.05, "JUMP") };
        e.tire(w, tired, why);
    }
    e.travel(w, Mover::Own, by);
    // Mojang ignores the height here.
    let off = flat2(sub(to, e.pos));
    let mode = e.p().mode;
    let wrong = off > 0.0625 && !mode.invulnerable();
    let accept = e.no_physics || (!wrong || !w.is_free(&old_box, Mover3::of(e), e.id)) && !hits_something_new(e, w, &old_box, to);
    if !accept && !lets(e, w, if wrong { "moved_wrongly" } else { "clipped_into_block" }, to) {
        e.teleport(start, yaw, pitch);
        fell(e, w, [0.0; 3], on_ground);
        e.moves.pop();
        return;
    }
    if let Some(last) = e.moves.last_mut() {
        last.1 = to;
    }
    e.pos = to;
    (e.yaw, e.pitch) = (yaw, pitch);
    let moved = sub(to, start);
    e.hit_wall = bits & 2 != 0;
    e.set_ground(w, on_ground, Some(moved));
    fell(e, w, moved, on_ground);
    let p = e.p();
    p.known_move = moved;
    p.tally.walked += flat2(moved).sqrt();
    p.moved_now = true;
    p.last_good = to;
    if up {
        e.fall = 0.0;
    }
    if e.p().cushion.is_some() && e.p().grace == 0 && (on_ground || e.in_water() || e.in_lava() || e.climbing(w) || e.is_spectator() || e.flags.gliding) {
        e.p().cushion = None;
    }
    way_made(e, w, moved);
    if w.heeds(On::Moved) && crate::pos::block_at(start) != crate::pos::block_at(to) {
        let ev = Event { to: crate::plugins::spot(w, e), ..crate::plugins::event(On::Moved) };
        crate::plugins::tell(Some(e), w, ev);
    }
}

/// `doCheckFallDamage`.
fn fell(e: &mut Entity, w: &mut World, way: V3, on_ground: bool) {
    let by = way[1];
    if !w.loaded(e.block()) {
        return;
    }
    if by < 0.0 {
        let from = [e.pos[0] - way[0], e.pos[1] - by, e.pos[2] - way[2]];
        crate::entity::inside::soften(e, w, from);
    }
    e.set_ground(w, on_ground, Some(way));
    let at = e.ground_block(w, 0.2);
    let s = w.get(at);
    let gone = e.touched_water || e.in_water();
    let fall = if gone { 0.0 } else { (e.fall - by.min(0.0)) * if e.in_lava() { 0.5 } else { 1.0 } };
    if on_ground && fall > 0.0 && std::mem::take(&mut e.p().dusty) {
        let n = (50.0 * fall).clamp(0.0, 200.0) as i32;
        let c = at.center();
        w.block_particles(vs_data::ids::particle::BLOCK, s, [c[0], c[1] + 0.5, c[2]], n, [0.3; 3], 0.15);
    }
    e.fell(w, by);
}

fn hits_something_new(e: &Entity, w: &World, old: &Aabb, to: V3) -> bool {
    let small = 1.0e-5f32 as f64;
    let new = grow(crate::geo::shifted(e.aabb(), sub(to, e.pos)), -small);
    let old = grow(*old, -small);
    let m = Mover3 { feet: old[1], ..Mover3::of(e).boundless() };
    w.walls(&new, m).iter().any(|b| overlap(b, &new) && !overlap(b, &old))
}

/// Riders know the effects of what they ride, as their client moves it.
fn tell_mount(e: &mut Entity, w: &World) {
    let on = e.vehicle.and_then(|v| w.entities.get(v));
    let now = on.and_then(|v| Some((v.id, v.ticks, &v.living.as_ref()?.effects)));
    let p = e.p();
    let (old, had) = &mut p.mounted;
    let (id, ticks, new) = now.unwrap_or((0, 0, const { &Vec::new() }));
    if had.is_empty() && new.is_empty() {
        return;
    }
    let mut out = Vec::new();
    for (x, _) in had.extract_if(.., |(x, _)| id != *old || new.iter().all(|n| n.kind != x.kind)) {
        if w.entities.get(*old).is_some() {
            let mut r = Writer::packet(play_out::REMOVE_MOB_EFFECT);
            r.varint(*old).varint(x.kind as i32);
            out.push(r);
        }
    }
    *old = id;
    for x in new {
        let end = if x.time < 0 { -1 } else { ticks.wrapping_add(x.time) };
        let known = had.iter_mut().find(|h| h.0.kind == x.kind);
        // What is told and what is there may be a tick apart.
        if known.as_ref().is_some_and(|h| h.0.level == x.level && (h.1 < 0) == (end < 0) && (h.1 - end).abs() <= 2) {
            continue;
        }
        out.push(crate::entity::living::effect_packet(id, x, false));
        match known {
            Some(h) => *h = (*x, end),
            None => had.push((*x, end)),
        }
    }
    out.iter().for_each(|w| p.send(w));
}

/// `checkMovementStatistics`: every way of moving is counted for itself, and most make hungry.
fn way_made(e: &mut Entity, w: &mut World, by: V3) {
    use custom_stat::*;
    if e.vehicle.is_some() || by == [0.0; 3] {
        return;
    }
    let cm = |d: f64| (d as f32 * 100.0).round() as i32;
    let (all, flat) = (cm(len(by)), cm(flat2(by).sqrt()));
    let (what, n, cost) = if e.flags.swimming {
        (SWIM_ONE_CM, all, 0.01)
    } else if e.water.eyes {
        (WALK_UNDER_WATER_ONE_CM, all, 0.01)
    } else if e.in_water() {
        (WALK_ON_WATER_ONE_CM, flat, 0.01)
    } else if e.climbing(w) {
        (CLIMB_ONE_CM, (by[1].max(0.0) * 100.0).round() as i32, 0.0)
    } else if e.on_ground {
        let how = if e.flags.sprinting { SPRINT_ONE_CM } else if e.pose == Pose::Crouching { CROUCH_ONE_CM } else { WALK_ONE_CM };
        (how, flat, if e.flags.sprinting { 0.1 } else { 0.0 })
    } else if e.flags.gliding {
        (AVIATE_ONE_CM, all, 0.0)
    } else {
        (FLY_ONE_CM, if flat > 25 { flat } else { 0 }, 0.0)
    };
    if n > 0 {
        e.count(Stat::general(what), n);
        if cost > 0.0 {
            let why = match what {
                SWIM_ONE_CM => "SWIM",
                WALK_UNDER_WATER_ONE_CM => "WALK_UNDERWATER",
                WALK_ON_WATER_ONE_CM => "WALK_ON_WATER",
                _ => "SPRINT",
            };
            e.tire(w, cost * n as f32 * 0.01, why);
        }
    }
}

// ---- death and beds ----

fn name_of_kind(kind: u16) -> Nbt {
    Compound::new().with("translate", format!("entity.minecraft.{}", data().entities[kind as usize].name).as_str()).into()
}

pub fn name_of(e: &Entity) -> Nbt {
    match e.player() {
        Some(p) => Nbt::from(p.profile.name.as_str()),
        None => e.name.clone().unwrap_or_else(|| name_of_kind(e.kind)),
    }
}

/// The name somebody gave to the weapon, if any, in brackets.
pub fn weapon_name(e: &Entity) -> Option<Nbt> {
    let name = e.gear(Gear::Hand).custom_name()?;
    let italic = Compound::new().with("text", "").with("italic", true).with("extra", vec![name]);
    Some(Compound::new().with("translate", "chat.square_brackets").with("with", vec![Nbt::from(italic)]).into())
}

/// Who strikes a player at this moment.
pub struct Blow {
    id: i32,
    name: Nbt,
    weapon: Option<Nbt>,
}

impl World {
    /// Notes down who is about to hit a player, for the message in case it is the last blow.
    pub fn strikes(&mut self, e: &Entity, t: &Entity) {
        if t.player().is_some() {
            self.blow = Some(Blow { id: e.id, name: self.title_of(e), weapon: weapon_name(e) });
        }
    }
}

/// What everyone reads when a player dies.
pub fn death_message(e: &Entity, w: &World, by: &Harm) -> Nbt {
    let d = &data().damages[by.kind as usize];
    // Whoever is behind it, then what hit, and otherwise the player who fought them last.
    let cause = by.by.or(by.direct);
    let near = |k: i32| if k == e.id { Some(e) } else { w.entities.get(k) };
    let (killer, weapon) = match cause {
        Some(k) => match (near(k), &w.blow, by.foe) {
            (Some(k), ..) => (Some(w.title_of(k)), weapon_name(k).filter(|_| by.by.is_some())),
            (_, Some(b), _) if b.id == k => (Some(b.name.clone()), b.weapon.clone()),
            (.., Some(f)) => (Some(name_of_kind(f.who.kind)), None),
            _ => (None, None),
        },
        None => (e.living.as_ref().and_then(|l| l.killer).and_then(near).map(|k| w.title_of(k)), None),
    };
    let mut key = format!("death.attack.{}", d.message_id);
    if by.kind == damage::FALL {
        key = if e.fall > 5.0 { "death.fell.accident.generic".into() } else { "death.attack.fall".into() };
    }
    let mut with = vec![w.title_of(e)];
    match killer {
        Some(k) if cause.is_some() => {
            with.push(k);
            if let Some(n) = weapon {
                key.push_str(".item");
                with.push(n);
            }
        }
        Some(k) if by.kind != damage::FALL => {
            key.push_str(".player");
            with.push(k);
        }
        _ => {}
    }
    Compound::new().with("translate", key.as_str()).with("with", with).into()
}

/// What plugins say about the death of a player.
pub struct Passing {
    /// Nothing for the usual text, and nothing within for none.
    text: Option<Option<Nbt>>,
    keeps: (bool, bool),
    drops: Option<Vec<Stack>>,
    xp: Option<i32>,
}

impl Default for Passing {
    fn default() -> Self {
        Self { text: None, keeps: (false, false), drops: None, xp: None }
    }
}

/// Asks plugins whether a player dies, and how. Nothing if they shall live.
pub fn passing(e: &mut Entity, w: &mut World, by: &Harm) -> Option<Passing> {
    use vs_plugin::kit::On;
    let rule = w.env.rules.keep_inventory || e.is_spectator();
    let text = crate::snbt::show(&death_message(e, w, by));
    let mut list = crate::entity::living::direct(w, by);
    if rule {
        list.push("keep".into());
    }
    let had: Vec<Stack> = if rule { Vec::new() } else { e.p().inv.slots.iter().filter(|s| !s.is_empty() && !crate::charms::vanishes(s)).cloned().collect() };
    let ev = vs_plugin::kit::Event {
        target: Some(crate::plugins::being(e)),
        by: by.foe(w).map(|f| crate::plugins::foe(w, &f)),
        screen: data().entries("damage_type").get(by.kind as usize).cloned().unwrap_or_default(),
        text: text.clone(),
        number: if rule { 0.0 } else { (e.p().xp_level * 7).min(100) as f64 },
        list,
        data: crate::paper::pack_items(&had),
        ..crate::plugins::event(On::Dying)
    };
    let (xp, rules) = (ev.number, rule);
    let new = crate::plugins::ask(Some(e), w, ev).ok()?;
    let has = |f: &str| new.list.iter().any(|l| l == f);
    // Whoever says nothing of keeping things has not changed the rule.
    let keeps = if has("keep") { (rules, rules) } else { (has("keep items"), has("keep level")) };
    Some(Passing {
        text: (new.text != text).then(|| crate::game::message(&new.text)),
        keeps,
        drops: has("other drops").then(|| crate::paper::unpack_items(&new.data)),
        xp: (new.number != xp).then_some(new.number as i32),
    })
}

pub fn died(e: &mut Entity, w: &mut World, by: Harm, says: Passing) {
    let asked = w.heeds(vs_plugin::kit::On::Dying);
    let usual = death_message(e, w, &by);
    let quiet = says.text.as_ref().is_some_and(Option::is_none);
    let text = says.text.flatten().unwrap_or(usual);
    let keeps = if asked { says.keeps.0 } else { w.env.rules.keep_inventory };
    e.p().keeps = asked.then_some(says.keeps);
    let at = e.block();
    e.p().died_at = Some((w.env.dimension, at));
    let spot = crate::people::Spot { world: w.env.dimension, at: e.pos, yaw: e.yaw, pitch: e.pitch };
    let t = &mut e.p().tally;
    (t.deaths, t.back) = (t.deaths + 1, Some(spot));
    let c = &mut e.p().counts;
    c.add(Stat::general(custom_stat::DEATHS), 1);
    c.reset(custom_stat::TIME_SINCE_DEATH);
    c.reset(custom_stat::TIME_SINCE_REST);
    let id = e.id;
    menu::close(e, w, false);
    let mut k = Writer::packet(play_out::PLAYER_COMBAT_KILL);
    k.varint(id);
    let shown = w.env.rules.show_deaths && !quiet;
    crate::say!("{} ({} {} {} in {})", crate::log::plain(&text), at.x, at.y, at.z, crate::log::place(w.env.dimension));
    if shown { text.clone() } else { Nbt::from("") }.write(&mut k);
    e.p().send(&k);
    let mut all = Writer::packet(play_out::SYSTEM_CHAT);
    text.write(&mut all);
    all.bool(false);
    if shown {
        w.posts.push((crate::discord::About::Deaths, crate::log::plain(&text)));
        match w.env.board.team(e.uuid).map_or(0, |t| t.deaths) {
            0 => w.shouts.push(crate::world::Shout { to: crate::world::To::All, packet: all }),
            1 => {}
            _ => w.score_news.push(crate::score::News::Obituary(id, text.clone())),
        }
    }
    // Packs may say what a player leaves behind. By itself the game has nothing there.
    if !e.is_spectator() && crate::packs::library().player_loot {
        e.drop_loot_of(w, &by);
    }
    if keeps {
        // Plugins may still drop something, though nothing is lost.
        says.drops.into_iter().flatten().for_each(|s| _ = e.drop_stack(w, s, true, false));
        w.spawn_experience(e.pos, says.xp.unwrap_or(0));
    } else if !e.is_spectator() {
        let all: Vec<Stack> = e.p().inv.slots.iter_mut().map(Stack::take).collect();
        let all: Vec<Stack> = all.into_iter().map(|s| if !crate::charms::vanishes(&s) { s } else { Stack::EMPTY }).collect();
        let all = says.drops.unwrap_or(all);
        let own = if asked && says.keeps.1 { 0 } else { (e.p().xp_level * 7).min(100) };
        let xp = says.xp.unwrap_or(own);
        let buried = w.env.set.graves && all.iter().any(|s| !s.is_empty());
        let items: Vec<i32> = if buried {
            // Out of reach is no place for a grave.
            let lost = e.pos[1] < w.low() as f64 || e.in_lava();
            let firm = e.p().stood.filter(|s| lost && s.0 == w.env.dimension).map(|s| s.1);
            let mut to = firm.unwrap_or(e.pos);
            to[1] = to[1].max(w.low() as f64 + 1.0);
            let hours = w.env.set.grave_hours as i64;
            let until = if hours > 0 { w.env.game_time + hours * 72_000 } else { 0 };
            let name = e.p().profile.name.clone();
            vec![crate::float::bury(w, to, &name, crate::float::Grave { who: e.uuid, items: all, xp, until })]
        } else {
            all.into_iter().filter_map(|s| e.drop_stack(w, s, true, false)).collect()
        };
        if w.env.death_info && !items.is_empty() {
            w.losses.push(crate::losses::Loss { who: e.uuid, world: w.env.dimension, at, items });
        }
        // The body keeps its experience; the new one starts without.
        let n = xp;
        if !buried && !crate::sculk::feed(w, e, n) {
            w.spawn_experience(e.pos, n);
        }
    }
    e.clear_fire();
    e.frozen = 0;
}

/// Gets a player out of bed.
pub fn left_bed(e: &mut Entity, w: &mut World, bed: BlockPos) {
    use vs_data::ids::{BlockTag, Prop};
    let s = w.get(bed);
    let mut to = add(bed.corner(), [0.5, 1.0, 0.5]);
    if s.tag(BlockTag::Beds) {
        w.set_all(bed, s.with_bool(Prop::Occupied, false));
        let foot = crate::pos::Dir::from_id(s.val(Prop::Facing));
        to = stand_near(e, w, bed, foot).unwrap_or(to);
        if s.kind() == vs_data::ids::Kind::StrawBedBlock {
            // Straw lasts for one night.
            w.destroy(bed, false);
        }
    }
    e.pose = Pose::Sleeping;
    e.set_pose(Pose::Standing);
    let mut a = Writer::packet(play_out::ANIMATE);
    a.varint(e.id).u8(0);
    e.tell_all(w, a);
    if e.player().is_some() {
        w.rarely(Some(&mut *e), Rare::Wake, |w, _| rare::at(w, bed));
        let (yaw, pitch) = (e.yaw, e.pitch);
        e.p().sleep = 0;
        e.teleport(to, yaw, pitch);
    } else {
        e.pos = to;
    }
}

/// A free place next to a bed.
pub fn stand_near(e: &Entity, w: &World, bed: BlockPos, facing: crate::pos::Dir) -> Option<V3> {
    let (fx, _, fz) = facing.offset();
    let right = facing.clockwise().offset();
    let around = [(1, 0), (1, -1), (0, -2), (0, 1), (-1, 0), (-1, -1), (1, -2), (1, 1), (-1, -2), (-1, 1)];
    for dy in [0, -1, 1] {
        for (side, along) in around {
            let p = BlockPos::new(bed.x + right.0 * side + fx * along, bed.y + dy, bed.z + right.2 * side + fz * along);
            if let Some(at) = stand_on(e, w, p) {
                return Some(at);
            }
        }
    }
    None
}

/// A free place around a respawn anchor.
pub fn stand_around(e: &Entity, w: &World, p: BlockPos) -> Option<V3> {
    let flat = [(0, -1), (-1, 0), (0, 1), (1, 0), (-1, -1), (1, -1), (-1, 1), (1, 1)];
    let places = [0, -1, 1].into_iter().flat_map(|y| flat.map(|(x, z)| p.add(x, y, z))).chain([p.add(0, 1, 0)]);
    places.into_iter().find_map(|p| stand_on(e, w, p))
}

/// `DismountHelper.findSafeDismountLocation`: where on this block a player can stand.
pub fn stand_on(e: &Entity, w: &World, p: BlockPos) -> Option<V3> {
    let mut parts = Vec::new();
    let below = p.rel(crate::pos::Dir::Down);
    w.solid_parts(w.get(p), p, Mover3::NOBODY, &mut parts);
    let top = parts.iter().map(|b| b[4]).fold(f64::MIN, f64::max);
    let y = if parts.is_empty() {
        w.solid_parts(w.get(below), below, Mover3::NOBODY, &mut parts);
        if parts.is_empty() {
            return None;
        }
        let t = parts.iter().map(|b| b[4]).fold(f64::MIN, f64::max);
        if t > p.y as f64 { t } else { p.y as f64 }
    } else {
        top
    };
    if parts.iter().all(|b| b[4] < y - 1e-6) || y - p.y as f64 > 1.0 {
        return None;
    }
    let at = [p.x as f64 + 0.5, y, p.z as f64 + 0.5];
    let r = 0.3;
    let b = [at[0] - r, y + 1e-7, at[2] - r, at[0] + r, y + 1.8, at[2] + r];
    w.is_free(&b, Mover3::NOBODY, e.id).then_some(at)
}

pub fn wrap_degrees(a: f32) -> f32 {
    let a = a % 360.0;
    if a >= 180.0 {
        a - 360.0
    } else if a < -180.0 {
        a + 360.0
    } else {
        a
    }
}

/// `ChunkTrackingView.contains`: the chunks a player gets. The outermost ones are only there for their neighbours.
pub fn in_view(center: ChunkPos, radius: i32, at: ChunkPos) -> bool {
    within(center, radius, at, 2)
}

/// `ChunkTrackingView.isWithinDistance`: a circle grown by `more` chunks on every side.
pub fn within(center: ChunkPos, radius: i32, at: ChunkPos, more: i32) -> bool {
    let d = |a: i32, b: i32| ((a - b).abs() - more).max(0) as i64;
    let (x, z) = (d(at.x, center.x), d(at.z, center.z));
    x * x + z * z < (radius as i64 * radius as i64)
}
