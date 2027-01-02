//! What only few plugins wait for. All of it goes to them as `On::Other`, with the name of the kind as the `text`. As long
//! as nobody waits for a kind, it costs a look at one number.

use crate::entity::Entity;
use crate::item::Stack;
use crate::plugins::{an_item, ask, being, block, event, tell};
use crate::world::World;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use vs_data::State;
use crate::pos::BlockPos;
use vs_net::nbt::Compound;
use vs_plugin::kit::{Being, Event, On, Player, Spot};

macro_rules! kinds {
    ($($(#[$d:meta])* $n:ident $t:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Rare { $($(#[$d])* $n,)* }

        impl Rare {
            pub const ALL: &[Rare] = &[$(Rare::$n,)*];

            pub fn name(self) -> &'static str {
                match self { $(Rare::$n => $t,)* }
            }
        }
    };
}

kinds! {
    /// The `item` of a player loses `number` of what it can take.
    WearItem "wear item",
    BreakItem "break item",
    /// `number` is by how much.
    Mend "mend",
    /// Somebody fills a bucket at `block`, on the side `screen`.
    FillBucket "fill bucket",
    /// An effect comes to `target` or leaves it. `screen` is why, `data` has the `old` and the `new` one.
    Effect "effect",
    /// `target` becomes something else, of the kind `list`. `screen` is why.
    Transform "transform",
    /// `target`, who is not a player, steps on `block`.
    Step "step",
    /// Lightning is about to strike at `to`.
    Lightning "lightning",
    Charge "charge",
    /// `number` is 1 if it begins.
    Glide "glide",
    Sprint "sprint",
    /// Into `number` smaller ones.
    Split "split",
    /// A lead is put on `target` and held by `by`.
    Lead "lead",
    Unlead "unlead",
    Despawn "despawn",
    /// The item `target` goes into `by`.
    Merge "merge",
    /// An item appears.
    Lies "lies",
    /// Anything has come into the world, or is about to leave it.
    Came "came",
    Gone "gone",
    /// A picture or frame is about to hang at `block`, on the side `screen`.
    Hang "hang",
    /// `screen` is why it falls.
    Unhang "unhang",
    /// Somebody puts something into a frame (`screen` is `place`), turns it or takes it out.
    Frame "frame",
    /// A boat or minecart is there.
    Vehicle "vehicle",
    HurtVehicle "hurt vehicle",
    BreakVehicle "break vehicle",
    MoveVehicle "move vehicle",
    /// The hopper at `block` is about to take the item `target`.
    Swallow "swallow",
    /// Farmland at `block` becomes `screen`.
    Moisture "moisture",
    /// `list` has why.
    Cauldron "cauldron",
    Note "note",
    Bell "bell",
    Sponge "sponge",
    /// `screen` is why, `by` who.
    LightTnt "light tnt",
    Pot "pot",
    Fertilize "fertilize",
    /// `target` is pushed by `to`, by `by`.
    Knock "knock",
    Jump "jump",
    /// `target`, who is not a player, goes through a portal.
    MobPortal "mob portal",
    /// The result of what lies in the menu `screen` is `item`, and `data` what lies there. `number` is what an anvil wants for it.
    Prepare "prepare",
    /// The furnace at `block` makes `item` out of `data`.
    Smelt "smelt",
    /// The `item` is about to burn for `number` ticks.
    Burn "burn",
    /// `number` is the experience.
    Extract "extract",
    /// `data` is what the bottles become.
    Brew "brew",
    /// The crafter at `block` makes `item`.
    Crafter "crafter",
    /// Something is done on a campfire.
    Cook "cook",
    /// `list` has the button, and then name and level of each. `number` is the price.
    Enchant "enchant",
    /// `list` has price, name and level of each of the three.
    Offers "offers",
    /// `number` chicks come out of the egg `target`.
    Egg "egg",
    /// `number` is the experience.
    Bottle "bottle",
    Firework "firework",
    /// Somebody buys `item` from `target`.
    Trade "trade",
    Wake "wake",
    /// Somebody fulfils a part of an advancement: `list` has both names.
    Criterion "criterion",
    /// `number` is the old level, `screen` the new one.
    Level "level",
    WorldSpawn "world spawn",
    /// `screen` is the rule and `list` its new value.
    Rule "rule",
    Difficulty "difficulty",
    /// `screen` is what was typed, `list` the answer.
    UnknownCommand "unknown command",
    MayUse "may use",
    /// Somebody will come back at `to` after dying.
    Home "home",
    /// Somebody learns the recipe `list`.
    Recipe "recipe",
    /// Somebody begins to see `target`.
    Track "track",
    Untrack "untrack",
    /// Somebody looks at the list of servers. `list` has the text and the version, `number` how many are here, `screen` from where, `to` how many may be.
    Ping "ping",
    /// Somebody is pushed by `to`.
    Velocity "velocity",
    /// Somebody takes the book out of a lectern.
    Lectern "lectern",
    /// `data` is what falls out of a broken block.
    Drops "drops",
    BlockXp "block xp",
    /// Somebody puts on or takes off armour. `screen` is where, `data` has the old and the new one.
    Worn "worn",
    /// Somebody picks up the arrow `target`.
    PickArrow "pick arrow",
    PickOrb "pick orb",
    /// `list` has the statistic, `number` what it was and `screen` what it is.
    Count "count",
    /// `number` is 1 if it begins.
    Swim "swim",
    /// Somebody moves in a way they cannot. `screen` is why, `number` becomes 1 if they may.
    FailMove "fail move",
    /// `number` has what is held down.
    Keys "keys",
    PickBlock "pick block",
    PickEntity "pick entity",
    HorseJump "horse jump",
    /// Somebody lets go of the `item` after `number` ticks.
    LetGo "let go",
    /// `number` is for how many ticks.
    Cooldown "cooldown",
    /// `to` is where it takes them.
    Riptide "riptide",
    /// Somebody flies on with the rocket `item`.
    Boost "boost",
    /// `screen` is the side, `text` why.
    OpenSign "open sign",
    /// Somebody takes `data` from what grows at `block`.
    Harvest "harvest",
    /// Somebody puts `target` down on the side `screen` of `block`.
    Put "put",
    /// Somebody changes the `item` of the armour stand `target`. `data` has what it wears there.
    Stand "stand",
    /// `target` gets the name `list`.
    Name "name",
    /// `target` gets the colour `number`.
    Dye "dye",
    /// `target` is ready to breed for `number` ticks.
    Love "love",
    /// `target` goes into the `item`. `data` has what comes out.
    Scoop "scoop",
    /// `number` is how much air is left.
    Air "air",
    /// `target` is at `to` now.
    Walk "walk",
    MobJump "mob jump",
    /// The spawner at `block` makes a `screen` at `to`.
    WillSpawn "will spawn",
    /// The spawner at `block` has made `target`.
    Spawner "spawner",
    /// A blow of `by` keeps somebody from blocking for `number` ticks.
    Shield "shield",
    /// `target` breaks the door at `block`.
    BreakDoor "break door",
    /// `target` gives `data` for the `item`.
    Barter "barter",
    /// `target` gets the profession `screen`.
    Career "career",
    /// `target` offers its trade `number` from now on.
    NewTrade "new trade",
    /// `target` has more of its trade `number`.
    Restock "restock",
    /// The cloud `target` reaches `list`.
    Cloud "cloud",
    /// `target` touches a portal at `block`. `screen` is the kind.
    Portal "portal",
    /// The clock goes on by `number` at once. `screen` is why.
    Skip "skip",
    Save "save",
    /// Somebody picks the trade `number`.
    PickTrade "pick trade",
    /// Somebody clicks the recipe `list`. `number` is 1 for as many as possible.
    BookClick "book click",
    /// `number` is what the `item` is good for.
    BrewFuel "brew fuel",
    /// `item` begins to be worked on at `block`, for `number` ticks. `screen` is by what.
    Begin "begin",
    /// `number` is 1 if only those who were invited may join from now on.
    Whitelist "whitelist",
    /// Somebody clicks something that is not here: `number`, `list` with `attack` or the hand.
    Strange "strange",
    /// `block` changes because of a neighbour, which is `screen` now and stands at `to`.
    Physics "physics",
    /// Something can be noticed at `to`: `screen`, in blocks around `number`.
    Noise "noise",
    /// `block` notices `screen` of `by`.
    Notice "notice",
    /// `target` drops the `item`.
    Lets "lets",
    /// What `target` wears or holds is another in `list`: `data` has the old and the new of each.
    Gear "gear",
    /// `block` gets the loot `data` out of the table `screen`.
    Loot "loot",
    /// The raid `data` comes to `screen`. `list` has who belongs to that.
    Raid "raid",
    /// The cart or boat `target` runs into `block`.
    Wall "wall",
    /// `target` hits `block`, which gives `number`.
    Target "target",
    /// `item` goes into the composter `block`. `number` is 1 if it gets fuller.
    Compost "compost",
    /// Somebody puts the `item` on the lectern `block`.
    BookPut "book put",
    /// Somebody turns the page from `list` to `number`.
    Page "page",
    /// Somebody picks what a stonecutter makes: `item`.
    Cut "cut",
    /// Somebody picks the pattern `screen` in a loom.
    Weave "weave",
    /// Somebody gets the map `data` for the `item`.
    Map "map",
    /// Somebody picks the effects `list` of the beacon `block`.
    PickEffect "pick effect",
    /// The wool of `target` grows again.
    Regrow "regrow",
    /// The bell at `block` shows those in `list`.
    Resonate "resonate",
    /// Somebody looks through the eyes of `target`, or no longer if `number` is 0.
    Watch "watch",
    /// `target` looks whether `by` stares at it. `number` is 1 if so.
    Stares "stares",
    /// The vault at `block` shows the `item`.
    Shows "shows",
    /// The border of the world of `to` changes: `list` has what, then the old and the new.
    Border "border",
    /// Creatures may appear around somebody.
    Around "around",
    /// `target` thinks about the chest `block`.
    Chest "chest",
    /// Somebody waits `number` ticks for the next orb.
    OrbWait "orb wait",
    /// Somebody, whose name is `screen`, comes and there is no room. `number` is 1 if they may come in all the same.
    Crowded "crowded",
    /// The slot `number` of somebody has something else: `data` has the old and the new.
    Slot "slot",
    /// Somebody gets hungry by `number`. `screen` is why.
    Hunger "hunger",
    /// The cart or boat `target` runs into `by`.
    Bump "bump",
    /// The dispenser at `block` puts `item` on `target`.
    Dress "dress",
    /// `target` takes the orb `by` in.
    Orbs "orbs",
    /// What `block` was is gone, but nobody has broken it.
    Destroy "destroy",
    /// Somebody gets the effect `data` from the beacon at `block`.
    Beacon "beacon",
    /// Somebody hits at something, before anything comes of it.
    Strike "strike",
    /// Somebody shears a hive or a pumpkin: `data` is what falls out.
    ShearBlock "shear block",
    /// A block breaks another one: `to` is which one did.
    BrokenBy "broken by",
    /// A vault or a trial spawner gives something.
    Gives "gives",
    /// A beacon starts or stops to work.
    Shines "shines",
    /// Whether an arrow may be used for a bow.
    Ready "ready",
    Load "load",
    Bat "bat",
    DeepSleep "deep sleep",
    AnvilWorn "anvil worn",
    /// Somebody looks for a structure: `list` is which ones, `number` how far, `screen` whether only new ones.
    Seek "seek",
    /// A structure is about to be made. Asked from the threads that make chunks, see `Ground`.
    Build "build",
    ChunkShown "chunk shown",
    Way "way",
    Inside "inside",
    Enter "enter",
    LeavePortal "leave portal",
    Hop "hop",
    /// What somebody says with a command.
    Said "said",
}

static WANTED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Whether any plugin wants to know.
#[inline]
pub fn on(k: Rare) -> bool {
    WANTED[k as usize >> 6].load(Relaxed) >> (k as usize & 63) & 1 != 0
}

/// Whether a plugin hears of everything, whatever others say.
static EVERY: AtomicBool = AtomicBool::new(false);

pub fn want_all() {
    want(|_| true);
    EVERY.store(true, Relaxed);
}

/// What plugins wait for from now on.
pub fn want(names: impl Fn(&str) -> bool) {
    if EVERY.load(Relaxed) {
        return;
    }
    let mut all = [0u64; WANTED.len()];
    for k in Rare::ALL.iter().filter(|k| names(k.name())) {
        all[*k as usize >> 6] |= 1 << (*k as usize & 63);
    }
    WANTED
        .iter()
        .zip(all)
        .for_each(|(w, b)| w.store(b, Relaxed));
}

thread_local! {
    static WHY: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
}

/// Runs `f`, and whatever plugins hear of meanwhile happens for this reason.
pub fn because<R>(why: &'static str, f: impl FnOnce() -> R) -> R {
    let old = WHY.replace(why);
    let r = f();
    WHY.set(old);
    r
}

/// Why what happens now happens, if somebody said so.
pub fn reason() -> &'static str {
    WHY.get()
}

/// Until it is dropped, what happens does so for this reason, unless there already is one.
pub struct Reason(&'static str);

pub fn at_least(why: &'static str) -> Reason {
    let old = WHY.get();
    if old.is_empty() {
        WHY.set(why);
    }
    Reason(old)
}

impl Drop for Reason {
    fn drop(&mut self) {
        WHY.set(self.0);
    }
}

/// Reasons why a creature comes into the world, in the words of Paper.
const ORIGINS: &[&str] = &[
    "natural", "jockey", "chunk_gen", "spawner", "trial_spawner", "egg", "spawner_egg", "lightning", "build_snowman", "build_irongolem", "build_coppergolem", "build_wither", "village_defense",
    "village_invasion", "breeding", "slime_split", "reinforcements", "nether_portal", "dispense_egg", "infection", "cured", "ocelot_baby", "silverfish_block", "mount", "trap", "ender_pearl", "shoulder_entity",
    "drowned", "sheared", "explosion", "raid", "patrol", "beehive", "piglin_zombified", "spell", "frozen", "metamorphosis", "duplication", "command", "enchantment", "ominous_item_spawner", "bucket",
    "potion_effect", "reanimate", "rehydration", "custom", "default",
];

pub fn origin(name: &str) -> &'static str {
    ORIGINS.iter().find(|o| **o == name).copied().unwrap_or("default")
}

/// Asks plugins whether a creature may stay that nobody has seen yet. They can already change it.
pub fn may_come(w: &mut World, id: i32) -> bool {
    let Some(e) = w.entities.get(id) else { return false };
    let (p, target, why) = (e.block(), being(e), e.why);
    let ev = Event { target: Some(target), block: block(w, p, w.get(p)), text: why.into(), ..event(On::Spawn) };
    ask(None, w, ev).is_ok()
}

thread_local! {
    static DIGS: std::cell::RefCell<Option<Player>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f`, in which `who` breaks a block.
pub fn digging<R>(who: &Entity, f: impl FnOnce() -> R) -> R {
    if !on(Rare::Drops) {
        return f();
    }
    DIGS.set(crate::plugins::person(who));
    let r = f();
    DIGS.set(None);
    r
}

pub fn digs() -> Option<Player> {
    DIGS.with_borrow(Clone::clone)
}

thread_local! {
    static BREAKER: std::cell::Cell<Option<BlockPos>> = const { std::cell::Cell::new(None) };
}

/// Runs `f`, in which the block at `p` breaks others.
pub fn broken_by<R>(p: BlockPos, f: impl FnOnce() -> R) -> R {
    let old = BREAKER.replace(Some(p));
    let r = f();
    BREAKER.set(old);
    r
}

pub fn breaker() -> Option<BlockPos> {
    BREAKER.get()
}

/// What plugins make of where a creature jumps to by itself within its world. Nothing if they refuse.
pub fn hop(e: &mut Entity, w: &mut World, to: crate::geo::V3) -> Option<crate::geo::V3> {
    if !on(Rare::Hop) || e.player().is_some() {
        return Some(to);
    }
    let ev = Event { to: Some(spot(w, to)), ..about(e) };
    let ev = w.rare(Some(e), Rare::Hop, ev)?;
    Some(ev.to.filter(|s| s.world == w.env.dimension.name()).map_or(to, |s| [s.x, s.y, s.z]))
}

/// Somebody looks for a structure.
pub struct Search<'a> {
    pub all: &'a crate::structure::Structures,
    pub kinds: Vec<usize>,
    pub from: BlockPos,
    pub reach: i32,
    pub fresh: bool,
}

impl Search<'_> {
    pub fn event(&self, world: &str) -> Event {
        let at = [self.from.x as f64, self.from.y as f64, self.from.z as f64];
        Event {
            to: Some(Spot { world: world.into(), ..vector(at) }),
            list: self.kinds.iter().map(|k| self.all.all[*k].name.clone()).collect(),
            number: self.reach as f64,
            screen: if self.fresh { "fresh".into() } else { String::new() },
            ..some()
        }
    }

    /// Looks, unless plugins have already said what there is.
    pub fn finish(mut self, ev: Option<Event>) -> Option<(BlockPos, usize)> {
        let ev = ev?;
        self.kinds = ev.list.iter().flat_map(|n| self.all.named(n)).collect();
        if ev.screen == "found" {
            return Some((crate::pos::block_at(ev.to.map(|s| [s.x, s.y, s.z])?), *self.kinds.first()?));
        }
        self.reach = (ev.number as i32).clamp(0, 100);
        self.fresh = ev.screen == "fresh";
        self.look()
    }

    pub fn look(self) -> Option<(BlockPos, usize)> {
        self.all.locate(&self.kinds, self.from, self.reach, self.fresh)
    }
}

pub fn why() -> String {
    WHY.get().into()
}

/// An event with nothing in it yet.
pub fn some() -> Event {
    event(On::Other)
}

pub fn about(e: &Entity) -> Event {
    Event {
        target: Some(being(e)),
        ..some()
    }
}

pub fn at(w: &World, p: BlockPos) -> Event {
    Event {
        block: block(w, p, w.get(p)),
        ..some()
    }
}

/// Something at `p` that becomes `s`.
pub fn becomes(w: &World, p: BlockPos, s: State) -> Event {
    Event {
        screen: crate::paper::state_name(s),
        ..at(w, p)
    }
}

/// Stacks for `data`, empty ones too.
pub fn pack(all: &[Stack]) -> Vec<u8> {
    crate::paper::pack_items(all)
}

/// What a plugin has left in an event.
pub fn item_of(ev: &Event) -> Stack {
    ev.item
        .as_ref()
        .and_then(|i| crate::plugins::stack(&i.data))
        .unwrap_or(Stack::EMPTY)
}

pub fn with_item(ev: Event, it: &Stack) -> Event {
    Event {
        item: an_item(it),
        ..ev
    }
}

pub fn with_data(ev: Event, c: Compound) -> Event {
    Event {
        data: crate::paper::pack(c),
        ..ev
    }
}

/// A point of this world.
pub fn spot(w: &World, at: crate::geo::V3) -> Spot {
    Spot {
        world: w.env.dimension.name().into(),
        ..vector(at)
    }
}

/// A direction, or how fast something is, in the place of a spot.
pub fn vector(v: crate::geo::V3) -> Spot {
    Spot {
        world: String::new(),
        x: v[0],
        y: v[1],
        z: v[2],
        yaw: 0.0,
        pitch: 0.0,
    }
}

pub fn who(w: &World, id: Option<i32>) -> Option<Being> {
    let id = id?;
    // Whoever acts is not in the world right now. For players, what is needed is known all the same.
    w.entities.get(id).map(being).or_else(|| {
        let uuid = w.entities.away(id)?;
        Some(Being { id: uuid, kind: "player".into(), name: w.env.names.get(&uuid)?.clone() })
    })
}

/// Whoever is behind a blow: what hit, or for shots the shot.
pub fn behind(w: &World, by: &crate::entity::Harm) -> Option<Being> {
    match by.direct {
        Some(d) if by.by != Some(d) && w.entities.get(d).is_some() => who(w, Some(d)),
        _ => by.foe(w).map(|f| crate::plugins::foe(w, &f)).or_else(|| who(w, by.by)),
    }
}

/// The player who leads `o` to something else, or takes its lead.
pub fn leader(w: &World, o: Option<&Entity>, to: &Entity) -> Option<Player> {
    crate::plugins::person(to).or_else(|| crate::plugins::person(w.entities.get(o?.leash()?)?))
}

/// Whether what somebody has just put down may stay.
pub fn put(e: &mut Entity, w: &mut World, id: i32, p: BlockPos, face: crate::pos::Dir, off: bool) -> bool {
    if !on(Rare::Put) {
        return true;
    }
    let Some(ev) = w.entities.get(id).map(about) else { return true };
    let ev = Event { block: at(w, p).block, screen: face.name().into(), list: vec![crate::plugins::hand(off)], ..ev };
    let ok = w.rare(Some(e), Rare::Put, ev).is_some();
    if !ok {
        w.remove_later(id);
    }
    ok
}

/// Somebody looks at the list of servers and waits for an answer.
pub struct Look {
    pub ev: Event,
    pub answer: std::sync::mpsc::SyncSender<Option<Event>>,
}

/// Those who look right now.
pub static LOOKS: std::sync::Mutex<Vec<Look>> = std::sync::Mutex::new(Vec::new());

impl crate::game::Game {
    /// Asks plugins about something that everybody has.
    pub(crate) fn rare_ok(&mut self, id: Option<i32>, k: Rare, ev: impl FnOnce(&Self) -> Event) -> Option<Event> {
        if !on(k) {
            return Some(ev(self));
        }
        let ev = Event { text: k.name().into(), ..ev(self) };
        self.plugins_hear(ev, id).ok()
    }

    pub(crate) fn answer_looks(&mut self) {
        if !on(Rare::Ping) {
            return;
        }
        for l in std::mem::take(&mut *LOOKS.lock().unwrap_or_else(|e| e.into_inner())) {
            _ = l.answer.try_send(self.rare_ok(None, Rare::Ping, |_| l.ev));
        }
    }
}

impl World {
    /// Looks for a structure, if plugins let it.
    pub fn seek(&mut self, e: Option<&mut Entity>, s: Search) -> Option<(BlockPos, usize)> {
        if !on(Rare::Seek) {
            return s.look();
        }
        let ev = self.rare(e, Rare::Seek, s.event(self.env.dimension.name()));
        s.finish(ev)
    }

    /// Asks plugins about something. Nothing if they refuse. Look at `on` first. `e` is whoever is not in the world right now.
    #[cold]
    pub fn rare(&mut self, e: Option<&mut Entity>, k: Rare, ev: Event) -> Option<Event> {
        ask(
            e,
            self,
            Event {
                text: k.name().into(),
                ..ev
            },
        )
        .ok()
    }

    /// Asks about a number of somebody.
    pub fn rare_ok_ev(&mut self, e: &mut Entity, k: Rare, n: i32) -> Option<i32> {
        let ev = Event { number: n as f64, ..about(e) };
        self.rare(Some(e), k, ev).map(|ev| ev.number as i32)
    }

    /// The same, if nothing is wanted but a yes. `ev` is only made if somebody waits for it.
    #[inline]
    pub fn rare_ok(
        &mut self,
        e: Option<&mut Entity>,
        k: Rare,
        ev: impl FnOnce(&World, Option<&Entity>) -> Event,
    ) -> bool {
        if !on(k) {
            return true;
        }
        let ev = ev(self, e.as_deref());
        self.rare(e, k, ev).is_some()
    }

    /// Tells plugins about something that has happened.
    #[inline]
    pub fn rarely(
        &mut self,
        e: Option<&mut Entity>,
        k: Rare,
        ev: impl FnOnce(&World, Option<&Entity>) -> Event,
    ) {
        if on(k) {
            let ev = Event {
                text: k.name().into(),
                ..ev(self, e.as_deref())
            };
            tell(e, self, ev);
        }
    }
}

#[test]
fn kinds_fit() {
    assert!(Rare::ALL.len() <= WANTED.len() * 64);
    want(|n| n == "gone");
    assert!(on(Rare::Gone) && !on(Rare::Came));
    want(|_| false);
}

/// Before a player hears of a new speed: plugins may change it or keep it from them.
pub fn told_speed(w: &mut World, e: &mut Entity) {
    if !e.sync_vel || !on(Rare::Velocity) || e.player().is_none() {
        return;
    }
    let ev = Event { to: Some(vector(e.vel)), ..about(e) };
    match w.rare(Some(e), Rare::Velocity, ev) {
        Some(ev) => e.vel = ev.to.map_or(e.vel, |t| [t.x, t.y, t.z]),
        None => e.sync_vel = false,
    }
}
