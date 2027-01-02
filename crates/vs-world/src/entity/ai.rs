//! What mobs decide to do, and how they get there.
//!
//! The goals of each kind come from the game's data and are translated once into a plain list. A mob itself only
//! keeps a few numbers per goal, so thinking touches little memory and allocates nothing.

use crate::rare::{self, Rare};
use crate::update::FluidBlock;
use vs_plugin::kit::{Event, On};
use crate::advance::{Feat, Snap};
use super::living::{ENCHANTS, Gear, Voice};
use super::mob::{self, bit};
use super::path::{self, Gait, Path, Walker, Way};
use super::physics::{Aim, Mover, Mover3};
use super::{Body, Entity, Harm, shot};
use own::{Own, Spell};
use crate::geo::{V3, add, dist2, flat2, grow, inflate, len, overlap, scale, sub, unit};
use crate::item::Stack;
use crate::player::wrap_degrees;
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::update::flag;
use crate::world::World;
use std::sync::LazyLock;
use vs_data::ids::{BlockTag as T, EntityTag, ItemTag, Kind, Prop, attribute as attr, block, damage, effect, entity, item, particle, sound};
use vs_data::{GoalInfo, data, default_state};
use vs_math::mth;
use vs_math::random::RandomSource;

pub mod glad;
pub mod grudge;
pub mod habits;
pub mod more;
pub mod breeze;
pub mod nether;
pub mod shulker;
pub mod sulfur;
pub mod dragon;
pub mod wither;
pub mod warden;
pub mod wild;
mod own;
pub mod village;

const MOVE: u8 = 1;
const LOOK: u8 = 2;
const JUMP: u8 = 4;
/// Only for plugins that take over finding targets.
const TARGET: u8 = 8;
const AIM: u8 = 8;

/// Whom a goal is about.
#[derive(Clone, Debug)]
enum Who {
    Player,
    Kinds(Vec<u16>),
    /// Everybody alive.
    Any,
}

#[derive(Clone, Debug)]
enum Goal {
    Float,
    LookAt { who: Who, far: f64, chance: f32 },
    LookAround,
    Stroll { speed: f64, every: i32, dry: Option<f32>, idle: bool },
    Swim { speed: f64, every: i32 },
    Fly { speed: f64 },
    Panic { speed: f64 },
    Breed { speed: f64 },
    Tempt { speed: f64, stop: f64 },
    FollowParent { speed: f64 },
    Melee { speed: f64, chase: bool },
    Pounce,
    Leap { up: f64 },
    Avoid { who: Who, far: f64, walk: f64, run: f64 },
    BuckOff { speed: f64 },
    ShunSun,
    FleeSun { speed: f64 },
    Graze,
    Swell,
    CubeFloat,
    CubeAttack,
    CubeTurn,
    CubeTempt,
    /// With the rule `universal_anger` one player's blow turns it against all of them.
    HateAll { others: bool },
    CubeSeek,
    CubeHop,
    Drift,
    SquidFlee,
    Bow { speed: f64, wait: i32, far: f64 },
    Throw { speed: f64, low: i32, high: i32, far: f64 },
    Crossbow { speed: f64, far: f64 },
    FollowOwner { speed: f64, start: f64, stop: f64 },
    Sit,
    Approach { speed: f64, within: f64 },
    Fireballs,
    GhastLook,
    GhastShoot,
    GhastWander,
    Beam,
    TakeBlock,
    LeaveBlock,
    Stare,
    /// The whole day of a villager.
    Live,
    // What to attack.
    Revenge { calls: bool, spares: bool },
    Nearest { who: Who, every: i32, see: bool, only_if: Only },
    Protect,
    Assist,
    StaredAt,
    /// What only a few kinds do.
    Wild(wild::Does),
    More(more::Act),
    Habit(habits::Habit),
    Own(own::Own),
    Warden,
    Horde,
    /// Charges with a spear.
    Spear,
    /// Shulkers.
    /// Withers that are not awake yet.
    Gather,
    Peek,
    Besiege,
    ToLava,
    Breeze,
}

/// Extra conditions for picking a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Only {
    Always,
    /// Only those the mob is angry at.
    Hated,
    /// Young turtles on land.
    Hatchlings,
    /// Not in daylight.
    Dark,
    Wild,
    /// Enemies of the village, except creepers.
    Monsters,
    /// At about the same height.
    Level,
    Grown,
    /// Hunts only once grown up itself.
    Adult,
    /// Along its wall.
    InView,
    /// Shulkers on a team go for monsters that are not.
    Allies,
    /// Not too close.
    Apart,
    /// Only with young ones to protect.
    Cubs,
    /// Everything, for those called Johnny.
    Johnny,
    /// What red foxes hunt first, and what white ones do.
    Red,
    White,
    WhiteHatchlings,
    /// Wolves of nobody, close by.
    Strays,
}

struct Plan {
    priority: i32,
    flags: u8,
    /// Needs its turn every tick, not every other.
    always: bool,
    goal: Goal,
}

struct Plans {
    goals: Vec<Plan>,
    targets: Vec<Plan>,
    gait: Gait,
    floats: bool,
    doors: bool,
}

/// What a goal remembers.
#[derive(Clone, Copy, Debug, Default)]
struct Memo {
    on: bool,
    who: Option<i32>,
    a: i32,
    b: i32,
    c: i32,
    /// Ticks until the path is worked out anew.
    path: i32,
    at: V3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Step {
    #[default]
    Wait,
    Go,
    Strafe,
    Jumping,
}

#[derive(Debug, Default)]
struct Nav {
    path: Option<Path>,
    speed: f64,
    target: Option<BlockPos>,
    reach: i32,
    tick: i32,
    checked: i32,
    checked_at: V3,
    node: Option<BlockPos>,
    waited: i64,
    limit: f64,
    last: i64,
    remade: i64,
    stale: bool,
    door: Option<BlockPos>,
}

/// How a mob moves its body.
#[derive(Debug, Default)]
struct Ctl {
    nav: Nav,
    step: Step,
    want: V3,
    speed: f64,
    strafe: (f32, f32),
    look: V3,
    turn: f32,
    tilt: f32,
    looking: i32,
    jump: bool,
    /// A command turned it this tick, so it does not look elsewhere.
    held: bool,
    /// Keep out of the sun when planning a way.
    shade: bool,
    /// For slimes: where to face, ticks until the next jump, and whether they attack.
    face: f32,
    hop: i32,
    /// A cube that is about to hop.
    sings: bool,
    leap: Hops,
    fierce: bool,
    /// Where squid and others without a path are drifting.
    drift: V3,
    phase: f32,
    pace: f32,
    steady_head: f32,
    steady: i32,
    /// Recent answers to whether somebody is in sight.
    seen: Vec<(i32, bool)>,
    wet: i32,
    /// Where a long jump could go, and the one that was chosen: its speed and its end.
    landings: Vec<BlockPos>,
    aim: (V3, V3),
}

/// How far a rabbit is with its hop.
#[derive(Debug, Default)]
struct Hops {
    /// Ticks to rest after landing.
    rest: i32,
    done: i32,
    length: i32,
    stood: bool,
    leaping: bool,
    /// How fast the next one goes.
    next: f64,
}

struct Mind {
    ctl: Ctl,
    goals: Vec<Memo>,
    targets: Vec<Memo>,
    locks: [Option<u8>; 3],
    target_lock: Option<u8>,
}

#[derive(Default)]
pub struct Brain {
    /// Can be bred, and does not hurry to vanish.
    pub animal: bool,
    /// Has young ones.
    pub ageable: bool,
    /// It was too young a tick ago.
    young: bool,
    /// Ticks it still shows that food made it grow, or that a golden dandelion did something.
    pub fed: u8,
    pub sealed: u8,
    /// An entity to sit down on once this one is in the world.
    pub wants_ride: Option<i32>,
    /// Who is to sit on this one.
    pub on_top: Option<u16>,
    halt: bool,
    /// Kinds of goals that plugins have taken over: moving, looking, jumping, finding targets.
    pub off: u8,
    /// Where the holder of the lead wants it to go.
    called: Option<(V3, f64)>,
    mind: Option<Box<Mind>>,
}

impl Brain {
    pub fn of(kind: u16) -> Self {
        use entity::*;
        let animal = matches!(
            kind,
            COW | MOOSHROOM | SHEEP | PIG | CHICKEN | WOLF | CAT | OCELOT | PARROT | HORSE | DONKEY | MULE | LLAMA | TRADER_LLAMA
                | CAMEL | CAMEL_HUSK | GOAT | FOX | RABBIT | PANDA | POLAR_BEAR | TURTLE | BEE | AXOLOTL | FROG | ARMADILLO
                | STRIDER | HOGLIN | SNIFFER | SKELETON_HORSE | ZOMBIE_HORSE | HAPPY_GHAST | NAUTILUS | ZOMBIE_NAUTILUS
        );
        let baby = data().entities[kind as usize].mob.as_ref().is_some_and(|m| m.baby.is_some());
        let undead = matches!(kind, ZOMBIE | HUSK | DROWNED | FROSTBITE | ZOMBIE_VILLAGER | ZOMBIFIED_PIGLIN | ZOGLIN | PIGLIN | PIGLIN_BRUTE);
        Self { animal, ageable: animal || baby && !undead, ..Self::default() }
    }

    /// Forgets the way it was going.
    pub fn stop(&mut self) {
        self.halt = true;
    }

    /// Walks after whoever holds the lead.
    pub fn follow_lead(&mut self, goal: V3, speed: f64) {
        self.called = Some((goal, speed));
    }

    /// Stops steering, but keeps its plans.
    pub fn wait(&mut self) {
        if let Some(m) = &mut self.mind {
            m.ctl.step = Step::Wait;
        }
    }
}


// ---- turning the game's data into plans ----

static PLANS: LazyLock<Vec<Option<Plans>>> = LazyLock::new(|| (0..data().entities.len()).map(|k| plans(k as u16)).collect());

/// The kinds behind one of Mojang's class names.
fn class(name: &str) -> Vec<u16> {
    use entity::*;
    let name = name.rsplit(['.', '$']).next().unwrap_or(name);
    match name {
        "AbstractVillager" => vec![VILLAGER, WANDERING_TRADER],
        "AbstractSkeleton" => vec![SKELETON, STRAY, BOGGED, PARCHED, WITHER_SKELETON],
        "AbstractIllager" => vec![PILLAGER, VINDICATOR, EVOKER, ILLUSIONER],
        "AbstractPiglin" => vec![PIGLIN, PIGLIN_BRUTE],
        "Zombie" => vec![ZOMBIE, HUSK, DROWNED, FROSTBITE, ZOMBIE_VILLAGER, ZOMBIFIED_PIGLIN],
        "Spider" => vec![SPIDER, CAVE_SPIDER],
        "Guardian" => vec![GUARDIAN, ELDER_GUARDIAN],
        "Raider" => vec![PILLAGER, VINDICATOR, EVOKER, ILLUSIONER, RAVAGER, WITCH],
        "Monster" => (0..data().entities.len() as u16)
            .filter(|k| data().entities[*k as usize].category == "monster" && !matches!(*k, SLIME | MAGMA_CUBE | GHAST | PHANTOM | SHULKER | HOGLIN | ENDER_DRAGON | SULFUR_CUBE | CAMEL_HUSK | ZOMBIE_HORSE | ZOMBIE_NAUTILUS | SKELETON_HORSE))
            .collect(),
        "Animal" => (0..data().entities.len() as u16).filter(|k| Brain::of(*k).animal).collect(),
        "Mob" => (0..data().entities.len() as u16).filter(|k| data().entities[*k as usize].mob.is_some()).collect(),
        "LivingEntity" => (0..data().entities.len() as u16).filter(|k| data().entities[*k as usize].is_living()).collect(),
        _ => {
            let mut snake = String::new();
            for (i, c) in name.chars().enumerate() {
                if c.is_uppercase() && i > 0 {
                    snake.push('_');
                }
                snake.extend(c.to_lowercase());
            }
            data().entity_id(&snake).into_iter().collect()
        }
    }
}

fn who(name: &str) -> Who {
    if name.ends_with("Player") { Who::Player } else { Who::Kinds(class(name)) }
}

fn plans(kind: u16) -> Option<Plans> {
    use entity::*;
    let info = data().entities[kind as usize].mob.as_ref()?;
    let read = |l: &[GoalInfo]| -> Vec<Plan> { l.iter().filter_map(|g| translate(kind, g)).collect() };
    let mut goals = read(&info.goals);
    let mut targets = read(&info.targets);
    let mut plan = |priority, flags, goal| goals.push(Plan { priority, flags, always: matches!(goal, Goal::Live), goal });
    if kind == RABBIT {
        // Only for the killer, see `habit_allows`.
        plan(4, MOVE | LOOK, Goal::Melee { speed: 1.4, chase: true });
        let mut aim = |priority, goal| targets.push(Plan { priority, flags: AIM, always: false, goal });
        aim(1, Goal::Revenge { calls: true, spares: false });
        for who in [Who::Player, Who::Kinds(vec![WOLF])] {
            aim(2, Goal::Nearest { who, every: half(10), see: true, only_if: Only::Always });
        }
    }
    let at = |kind_far: f64| Goal::LookAt { who: Who::Player, far: kind_far, chance: 0.02 };
    let stroll = |speed| Goal::Stroll { speed, every: 120, dry: Some(0.001), idle: true };
    // Kinds that Mojang drives in another way get goals that come close.
    match kind {
        VILLAGER | WANDERING_TRADER => {
            if kind == VILLAGER {
                plan(0, JUMP, Goal::Float);
                plan(3, MOVE | LOOK, Goal::Live);
            } else {
                plan(0, JUMP, Goal::Float);
                plan(0, 0, Goal::Own(Own::Drink { milk: false }));
                plan(0, 0, Goal::Own(Own::Drink { milk: true }));
                plan(1, JUMP | MOVE, Goal::Own(Own::Trading));
                let foes = [(class("Zombie"), 8.0), (vec![EVOKER], 12.0), (vec![VINDICATOR], 8.0), (vec![VEX], 8.0), (vec![PILLAGER], 15.0), (vec![ILLUSIONER], 12.0), (vec![ZOGLIN], 10.0)];
                for (who, far) in foes {
                    plan(1, MOVE, Goal::Avoid { who: Who::Kinds(who), far, walk: 0.5, run: 0.5 });
                }
                plan(1, MOVE, Goal::Panic { speed: 0.5 });
                plan(1, LOOK, Goal::Own(Own::LookAtCustomer));
                plan(2, MOVE, Goal::Own(Own::WanderTo { speed: 0.35 }));
                plan(4, MOVE, Goal::Own(Own::GoHome { speed: 0.35 }));
                plan(8, MOVE, stroll(0.35));
                plan(9, MOVE | LOOK, Goal::LookAt { who: Who::Player, far: 3.0, chance: 1.0 });
                plan(10, LOOK, Goal::LookAt { who: Who::Kinds(class("Mob")), far: 8.0, chance: 0.02 });
            }
        }
        CAMEL | GOAT | ARMADILLO | SNIFFER | FROG => {
            let (run, tempted, about) = if kind == CAMEL { (4.0, 2.5, 2.0) } else { (2.0, 1.25, 1.0) };
            let stop = match kind {
                CAMEL | SNIFFER => 3.5,
                ARMADILLO => 2.0,
                _ => 2.5,
            };
            if kind != FROG {
                plan(0, JUMP, Goal::Float);
            }
            plan(1, MOVE, Goal::Panic { speed: run });
            plan(2, MOVE | LOOK, Goal::Breed { speed: 1.0 });
            plan(3, MOVE | LOOK, Goal::Tempt { speed: tempted, stop });
            if !matches!(kind, SNIFFER | FROG) {
                plan(4, MOVE, Goal::FollowParent { speed: tempted });
            }
            plan(6, LOOK, at(6.0));
            if matches!(kind, CAMEL | ARMADILLO) {
                plan(7, LOOK, Goal::LookAround);
            }
            use wild::Does::*;
            match kind {
                GOAT => {
                    plan(3, MOVE | LOOK, Goal::Wild(Ram));
                    plan(4, MOVE | LOOK, Goal::Wild(Leap { high: 5, wide: 5, frog: false }));
                }
                FROG => {
                    plan(1, MOVE | LOOK, Goal::Wild(Tongue));
                    plan(4, MOVE | LOOK, Goal::Wild(Leap { high: 2, wide: 4, frog: true }));
                    plan(3, MOVE, Goal::Wild(Spawn));
                    plan(4, MOVE, Goal::Wild(Ashore { far: 8, speed: 1.5 }));
                    plan(5, MOVE, Goal::Wild(Croak));
                    plan(5, MOVE, Goal::Swim { speed: 0.75, every: 0 });
                }
                ARMADILLO => plan(0, MOVE | LOOK | JUMP, Goal::Wild(BallUp)),
                SNIFFER => plan(4, MOVE | LOOK, Goal::Wild(Dig)),
                CAMEL => plan(5, MOVE, Goal::Wild(Sit)),
                _ => {}
            }
            plan(5, MOVE, Goal::Wild(Mull { speed: about }));
        }
        SKELETON | STRAY | BOGGED | PARCHED | WITHER_SKELETON => {
            let wait = if matches!(kind, BOGGED | PARCHED) { 50 } else { 20 };
            plan(4, MOVE | LOOK, Goal::Bow { speed: 1.0, wait, far: 15.0 });
        }
        ZOMBIE | HUSK | FROSTBITE | ZOMBIE_VILLAGER => plan(1, MOVE, Goal::Own(Own::BreakDoor { hard: true })),
        BREEZE => {
            plan(0, JUMP, Goal::Float);
            plan(1, MOVE | LOOK, Goal::Breeze);
        }
        PIGLIN | PIGLIN_BRUTE | HOGLIN | ZOGLIN => {
            plan(0, JUMP, Goal::Float);
            plan(1, MOVE | LOOK, Goal::Horde);
        }
        WARDEN => {
            plan(0, JUMP, Goal::Float);
            plan(1, MOVE | LOOK, Goal::Warden);
        }
        CREAKING => {
            plan(0, JUMP, Goal::Float);
            plan(1, MOVE | LOOK, Goal::More(more::Act::Creak));
            plan(5, MOVE, stroll(0.3));
            plan(6, LOOK, at(8.0));
        }
        FOX => {
            let mut hunt = |priority, who, only_if, every| targets.push(Plan { priority, flags: AIM, always: false, goal: Goal::Nearest { who: Who::Kinds(who), every: half(every), see: false, only_if } });
            hunt(4, vec![CHICKEN, RABBIT], Only::Red, 10);
            hunt(4, vec![TURTLE], Only::Hatchlings, 10);
            hunt(4, vec![COD, SALMON, TROPICAL_FISH], Only::White, 20);
            hunt(6, vec![COD, SALMON, TROPICAL_FISH], Only::Red, 20);
            hunt(6, vec![CHICKEN, RABBIT], Only::White, 10);
            hunt(6, vec![TURTLE], Only::WhiteHatchlings, 10);
        }
        AXOLOTL | NAUTILUS | ZOMBIE_NAUTILUS | TADPOLE => {
            let (breed, tempt, stop, swim) = match kind {
                AXOLOTL => (0.2, 0.5, 2.5, 0.5),
                NAUTILUS => (0.4, 1.3, 3.5, 1.0),
                ZOMBIE_NAUTILUS => (0.4, 0.9, 3.5, 1.0),
                _ => (0.5, 1.25, 2.5, 0.5),
            };
            plan(2, MOVE | LOOK, Goal::Breed { speed: breed });
            plan(3, MOVE | LOOK, Goal::Tempt { speed: tempt, stop });
            plan(4, MOVE, Goal::Swim { speed: swim, every: 0 });
            if kind == AXOLOTL {
                plan(3, MOVE, Goal::FollowParent { speed: 0.6 });
                plan(0, MOVE | LOOK | JUMP, Goal::Wild(wild::Does::PlayDead));
                plan(1, MOVE | LOOK, Goal::Wild(wild::Does::Hunt));
                plan(4, MOVE, Goal::Wild(wild::Does::IntoWater));
            }
        }
        HAPPY_GHAST => {
            goals.clear();
            let mut plan = |priority, flags, goal| goals.push(Plan { priority, flags, always: false, goal });
            plan(0, JUMP, Goal::Float);
            plan(1, MOVE, Goal::Panic { speed: 2.0 });
            plan(1, MOVE | LOOK, Goal::Wild(wild::Does::Drift));
            plan(2, MOVE | LOOK, Goal::Tempt { speed: 1.25, stop: 3.0 });
            plan(3, MOVE | LOOK, Goal::Wild(wild::Does::Tag));
        }
        ALLAY => {
            plan(1, MOVE, Goal::Panic { speed: 2.5 });
            plan(2, MOVE | LOOK, Goal::Wild(wild::Does::Serve));
        }
        COPPER_GOLEM => {
            plan(0, JUMP, Goal::Float);
            plan(1, MOVE, Goal::Panic { speed: 1.5 });
            plan(2, MOVE | LOOK, Goal::Wild(wild::Does::Carry));
            plan(5, MOVE, stroll(1.0));
            plan(6, LOOK, at(6.0));
            plan(7, MOVE | LOOK, Goal::LookAround);
        }
        _ => {}
    }
    goals.iter_mut().chain(&mut targets).for_each(|p| p.always = always(&p.goal));
    // Stable: goals of equal rank keep the order in which they were added.
    goals.sort_by_key(|p| p.priority);
    targets.sort_by_key(|p| p.priority);
    let n = info.navigation.as_str();
    let gait = match kind {
        AXOLOTL | DROWNED | TURTLE | FROG => Gait::Both,
        COD | SALMON | PUFFERFISH | TROPICAL_FISH | DOLPHIN | GUARDIAN | ELDER_GUARDIAN | TADPOLE | NAUTILUS | ZOMBIE_NAUTILUS => Gait::Swim,
        ALLAY | HAPPY_GHAST => Gait::Fly,
        _ if n.contains("Flying") => Gait::Fly,
        _ => Gait::Walk,
    };
    let floats = matches!(kind, ALLAY | ARMADILLO | CAMEL | CAMEL_HUSK | GOAT | HAPPY_GHAST | PARROT | SNIFFER | WITHER | CREAKING | WARDEN | VILLAGER)
        || kind != BEE && goals.iter().any(|p| matches!(p.goal, Goal::Float | Goal::CubeFloat));
    goals.iter_mut().filter(|p| matches!(p.goal, Goal::Live | Goal::Wild(_) | Goal::Warden | Goal::Breeze | Goal::Horde)).for_each(|p| p.always = true);
    Some(Plans { goals, targets, gait, floats, doors: matches!(kind, VILLAGER | VINDICATOR | PIGLIN | PIGLIN_BRUTE) })
}

/// Whether creatures of this kind plan to swim at the surface.
pub fn floats(kind: u16) -> bool {
    PLANS[kind as usize].as_ref().is_none_or(|p| p.floats)
}

fn always(g: &Goal) -> bool {
    use Goal::*;
    if let Own(o) = g {
        return own::always(o);
    }
    if let More(a) = g {
        return more::always(a);
    }
    if let Habit(h) = g {
        return habits::always(h);
    }
    matches!(
        g,
        LookAround | Besiege | ToLava | Melee { .. } | Pounce | CubeFloat | CubeAttack | CubeHop | Bow { .. } | Throw { .. } | Crossbow { .. } | Fireballs | GhastLook | GhastShoot | Beam | Swell | Float | SquidFlee
    )
}

fn translate(kind: u16, g: &GoalInfo) -> Option<Plan> {
    use entity::*;
    let speed = g.num("speedModifier");
    let n = |k: &str| g.num(k);
    let name = g.name.rsplit(['$', '.']).next().unwrap_or(&g.name);
    let name = name.rsplit(':').next().unwrap_or(name);
    let (flags, goal) = match name {
        "FloatGoal" | "FoxFloatGoal" => (JUMP, Goal::Float),
        "LookAtPlayerGoal" | "FoxLookAtPlayerGoal" | "PandaLookAtPlayerGoal" | "InteractGoal" => {
            (LOOK, Goal::LookAt { who: who(g.text("lookAtType")), far: n("lookDistance"), chance: n("probability") as f32 })
        }
        "RandomLookAroundGoal" => (MOVE | LOOK, Goal::LookAround),
        "WaterAvoidingRandomStrollGoal" => {
            (MOVE, Goal::Stroll { speed, every: every(g), dry: Some(n("probability") as f32), idle: g.on("checkNoActionTime") })
        }
        "RandomStrollGoal" | "TurtleRandomStrollGoal" | "GolemRandomStrollInVillageGoal" => {
            (MOVE, Goal::Stroll { speed, every: every(g), dry: None, idle: g.on("checkNoActionTime") })
        }
        "RandomSwimmingGoal" | "FishSwimGoal" => (MOVE, Goal::Swim { speed, every: every(g) }),
        "WaterAvoidingRandomFlyingGoal" | "ParrotWanderGoal" | "BeeWanderGoal" => (MOVE, Goal::Fly { speed: if speed > 0.0 { speed } else { 1.0 } }),
        "PanicGoal" | "MountPanicGoal" | "TamableAnimalPanicGoal" | "FoxPanicGoal" | "PandaPanicGoal" | "TurtlePanicGoal" | "RabbitPanicGoal" => {
            (MOVE, Goal::Panic { speed })
        }
        "BreedGoal" | "FoxBreedGoal" | "PandaBreedGoal" | "TurtleBreedGoal" => (MOVE | LOOK, Goal::Breed { speed }),
        "TemptGoal" | "CatTemptGoal" | "OcelotTemptGoal" => (MOVE | LOOK, Goal::Tempt { speed, stop: n("stopDistance").max(1.0) }),
        "FollowParentGoal" | "FoxFollowParentGoal" => (0, Goal::FollowParent { speed }),
        "MeleeAttackGoal" | "ZombieAttackGoal" | "RangedZombieMeleeAttackGoal" | "SpiderAttackGoal" | "FoxMeleeAttackGoal" | "PolarBearMeleeAttackGoal" | "PandaAttackGoal"
        | "DrownedAttackGoal" | "BeeAttackGoal" | "RabbitAttackGoal" => (MOVE | LOOK, Goal::Melee { speed, chase: g.on("followingTargetEvenIfNotSeen") }),
        "WitherDoNothingGoal" => (MOVE | JUMP | LOOK, Goal::Gather),
        "ShulkerPeekGoal" => (0, Goal::Peek),
        "ShulkerAttackGoal" => (MOVE | LOOK, Goal::Besiege),
        "ShulkerNearestAttackGoal" => {
            (AIM, Goal::Nearest { who: Who::Player, every: n("randomInterval") as i32, see: g.on("mustSee"), only_if: Only::InView })
        }
        "StriderGoToLavaGoal" => (MOVE | JUMP, Goal::ToLava),
        "SpearUseGoal" => (MOVE | LOOK, Goal::Spear),
        "OcelotAttackGoal" => (MOVE | LOOK, Goal::Pounce),
        "LeapAtTargetGoal" => (MOVE | JUMP, Goal::Leap { up: n("yd") }),
        "AvoidEntityGoal" | "WolfAvoidEntityGoal" | "CatAvoidEntityGoal" | "OcelotAvoidEntityGoal" | "RabbitAvoidEntityGoal" | "PandaAvoidGoal" => {
            let far = if n("maxDist") > 0.0 { n("maxDist") } else { 6.0 };
            (MOVE, Goal::Avoid { who: who(g.text("avoidClass")), far, walk: n("walkSpeedModifier"), run: n("sprintSpeedModifier") })
        }
        "RunAroundLikeCrazyGoal" => (MOVE, Goal::BuckOff { speed }),
        "RestrictSunGoal" => (0, Goal::ShunSun),
        "FleeSunGoal" => (MOVE, Goal::FleeSun { speed }),
        "EatBlockGoal" => (MOVE | LOOK | JUMP, Goal::Graze),
        "ResetUniversalAngerTargetGoal" => (0, Goal::HateAll { others: g.on("alertOthersOfSameType") }),
        "SwellGoal" => (MOVE, Goal::Swell),
        "CubeMobFloatGoal" => (JUMP | MOVE, Goal::CubeFloat),
        "CubeMobAttackGoal" => (LOOK, Goal::CubeAttack),
        "CubeMobRandomDirectionGoal" => (LOOK, Goal::CubeTurn),
        "SulfurCubeTemptGoal" => (LOOK, Goal::CubeTempt),
        "SulfurCubeSearchForItemsGoal" => (LOOK, Goal::CubeSeek),
        "CubeMobKeepOnJumpingGoal" => (JUMP | MOVE, Goal::CubeHop),
        "SquidRandomMovementGoal" => (0, Goal::Drift),
        "SquidFleeGoal" => (0, Goal::SquidFlee),
        "RangedBowAttackGoal" => {
            let far = n("attackRadiusSqr").sqrt();
            (MOVE | LOOK, Goal::Bow { speed, wait: n("attackIntervalMin") as i32, far: if far > 0.0 { far } else { 15.0 } })
        }
        "RangedAttackGoal" | "LlamaRangedAttackGoal" | "DrownedTridentAttackGoal" => {
            (MOVE | LOOK, Goal::Throw { speed, low: n("attackIntervalMin") as i32, high: n("attackIntervalMax") as i32, far: n("attackRadius") })
        }
        // How often they throw depends on the difficulty.
        "RangedZombieRangedAttackGoal" => (MOVE | LOOK, Goal::Throw { speed, low: 0, high: 0, far: n("attackRadius") }),
        "RangedCrossbowAttackGoal" => (MOVE | LOOK, Goal::Crossbow { speed, far: n("attackRadiusSqr").sqrt() }),
        "FollowOwnerGoal" => (MOVE | LOOK, Goal::FollowOwner { speed, start: n("startDistance"), stop: n("stopDistance") }),
        "SitWhenOrderedToGoal" => (MOVE | JUMP, Goal::Sit),
        "MoveTowardsTargetGoal" => (MOVE | LOOK, Goal::Approach { speed, within: n("within") }),
        "BlazeAttackGoal" => (MOVE | LOOK, Goal::Fireballs),
        "GhastLookGoal" => (LOOK, Goal::GhastLook),
        "GhastShootFireballGoal" => (0, Goal::GhastShoot),
        "RandomFloatAroundGoal" => (MOVE, Goal::GhastWander),
        "GuardianAttackGoal" => (MOVE | LOOK, Goal::Beam),
        "EndermanTakeBlockGoal" => (0, Goal::TakeBlock),
        "EndermanLeaveBlockGoal" => (0, Goal::LeaveBlock),
        "EndermanFreezeWhenLookedAt" => (MOVE | JUMP, Goal::Stare),
        "ShulkerDefenseAttackGoal" => {
            (AIM, Goal::Nearest { who: Who::Any, every: n("randomInterval") as i32, see: g.on("mustSee"), only_if: Only::Allies })
        }
        "HurtByTargetGoal" | "BeeHurtByOtherGoal" | "LlamaHurtByTargetGoal" | "PolarBearHurtByTargetGoal" | "PandaHurtByTargetGoal" => {
            (AIM, Goal::Revenge { calls: g.on("alertSameType"), spares: g.text("toIgnoreDamage").ends_with("Raider") })
        }
        "OwnerHurtByTargetGoal" => (AIM, Goal::Protect),
        "OwnerHurtTargetGoal" => (AIM, Goal::Assist),
        "EndermanLookForPlayerGoal" => (AIM, Goal::StaredAt),
        "NearestAttackableTargetGoal" | "SpiderTargetGoal" | "NonTameRandomTargetGoal" | "BeeBecomeAngryTargetGoal" | "NearestAttackableWitchTargetGoal"
        | "GuardianAttackableTargetGoal" | "LlamaAttackWolfGoal" => {
            let t = g.text("targetType").rsplit(['.', '$']).next().unwrap_or_default().to_owned();
            let neutral = matches!(kind, WOLF | POLAR_BEAR | ZOMBIFIED_PIGLIN | IRON_GOLEM | BEE | ENDERMAN);
            let mut prey = who(&t);
            match (kind, t.as_str()) {
                (WOLF, "Animal") => prey = Who::Kinds(vec![SHEEP, RABBIT, FOX]),
                (WITHER, _) => prey = Who::Kinds(class("LivingEntity").into_iter().filter(|k| wither::fights(*k)).collect()),
                (FOX, "Animal") => prey = Who::Kinds(vec![CHICKEN, RABBIT]),
                (FOX, "AbstractFish") => prey = Who::Kinds(vec![COD, SALMON, TROPICAL_FISH]),
                (TRADER_LLAMA, "Zombie") => prey = Who::Kinds(vec![ZOMBIE, HUSK, DROWNED, FROSTBITE, ZOMBIE_VILLAGER]),
                (GUARDIAN | ELDER_GUARDIAN, _) => prey = Who::Kinds(vec![PLAYER, SQUID, GLOW_SQUID, AXOLOTL]),
                (SNOW_GOLEM, "Mob") => prey = Who::Kinds((0..data().entities.len() as u16).filter(|k| data().entities[*k as usize].category == "monster").collect()),
                _ => {}
            }
            let only_if = match (name, t.as_str()) {
                _ if matches!(kind, GUARDIAN | ELDER_GUARDIAN) => Only::Apart,
                _ if matches!(kind, SNOW_GOLEM | WITHER) => Only::Always,
                (_, "Player") if matches!(kind, SLIME | MAGMA_CUBE | GHAST) => Only::Level,
                (_, "AbstractVillager") if kind == RAVAGER => Only::Grown,
                (_, "Fox") if kind == POLAR_BEAR => Only::Adult,
                ("SpiderTargetGoal", _) => Only::Dark,
                (_, "Turtle") => Only::Hatchlings,
                ("NonTameRandomTargetGoal", _) => Only::Wild,
                ("LlamaAttackWolfGoal", _) => Only::Strays,
                (_, "Player") if neutral => Only::Hated,
                (_, "Mob") if kind == IRON_GOLEM => Only::Monsters,
                (_, "LivingEntity" | "Mob") => return None,
                _ => Only::Always,
            };
            (AIM, Goal::Nearest { who: prey, every: n("randomInterval") as i32, see: g.on("mustSee"), only_if })
        }
        "ObtainRaidLeaderBannerGoal" => (MOVE, Goal::Own(Own::Banner)),
        "PathfindToRaidGoal" => (MOVE, Goal::Own(Own::ToRaid)),
        "LongDistancePatrolGoal" => (MOVE, Goal::Own(Own::Patrol { speed, leader: n("leaderSpeedModifier") })),
        "RaiderMoveThroughVillageGoal" => (MOVE, Goal::Own(Own::Beds { speed })),
        "RaiderCelebration" => (MOVE, Goal::Own(Own::Cheer)),
        "HoldGroundAttackGoal" => (MOVE | LOOK, Goal::Own(Own::Hold { far: n("hostileRadiusSqr").sqrt() })),
        "VindicatorBreakDoorGoal" => (MOVE, Goal::Own(Own::BreakDoor { hard: false })),
        "VindicatorJohnnyAttackGoal" => {
            let all = class("LivingEntity").into_iter().filter(|k| *k != ARMOR_STAND).collect();
            (AIM, Goal::Nearest { who: Who::Kinds(all), every: 0, see: true, only_if: Only::Johnny })
        }
        "EvokerCastingSpellGoal" | "SpellcasterCastingSpellGoal" => (MOVE | LOOK, Goal::Own(Own::Casting)),
        "EvokerSummonSpellGoal" => (0, Goal::Own(Own::Cast(Spell::Vexes))),
        "EvokerAttackSpellGoal" => (0, Goal::Own(Own::Cast(Spell::Fangs))),
        "EvokerWololoSpellGoal" => (0, Goal::Own(Own::Cast(Spell::Wololo))),
        "IllusionerMirrorSpellGoal" => (0, Goal::Own(Own::Cast(Spell::Vanish))),
        "IllusionerBlindnessSpellGoal" => (0, Goal::Own(Own::Cast(Spell::Blind))),
        "NearestHealableRaiderTargetGoal" => (AIM, Goal::Own(Own::HealRaiders)),
        "VexChargeAttackGoal" => (MOVE, Goal::Own(Own::Charge)),
        "VexRandomMoveGoal" => (MOVE, Goal::Own(Own::Haunt)),
        "VexCopyOwnerTargetGoal" => (AIM, Goal::Own(Own::OwnersTarget)),
        "PhantomAttackStrategyGoal" => (0, Goal::Own(Own::Swoop)),
        "PhantomSweepAttackGoal" => (MOVE, Goal::Own(Own::Sweep)),
        "PhantomCircleAroundAnchorGoal" => (MOVE, Goal::Own(Own::Circle)),
        "PhantomAttackPlayerTargetGoal" => (0, Goal::Own(Own::Prey)),
        "MoveTowardsRestrictionGoal" => (MOVE, Goal::Own(Own::GoHome { speed })),
        "MoveThroughVillageGoal" => (MOVE, Goal::Own(Own::Village { speed, far: n("distanceToPoi") })),
        "PolarBearAttackPlayersGoal" => (AIM, Goal::Nearest { who: Who::Player, every: half(20), see: true, only_if: Only::Cubs }),
        _ => match more::translate(kind, name, speed) {
            Some((flags, act)) => (flags, Goal::More(act)),
            None => {
                let (flags, habit) = habits::translate(kind, name, g)?;
                (flags, Goal::Habit(habit))
            }
        },
    };
    Some(Plan { priority: g.priority, flags, always: false, goal })
}

fn every(g: &GoalInfo) -> i32 {
    let n = g.num("interval") as i32;
    if n > 0 { n } else { 120 }
}

/// `reducedTickDelay`: goals only get every other tick.
const fn half(n: i32) -> i32 {
    (n + 1) / 2
}

// ---- senses ----

fn alive(w: &World, id: Option<i32>) -> Option<&Entity> {
    w.entities.get(id?).filter(|e| e.alive() && !e.is_dead())
}

impl Ctl {
    fn sees(&mut self, w: &World, e: &Entity, id: i32) -> bool {
        if let Some(s) = self.seen.iter().find(|s| s.0 == id) {
            return s.1;
        }
        let yes = w.entities.get(id).is_some_and(|o| crate::combat::sees(w, e, o));
        self.seen.push((id, yes));
        yes
    }

    fn look_at(&mut self, e: &Entity, at: V3) {
        let i = e.info().mob.as_ref();
        self.look_with(at, i.map_or(10.0, |i| i.head_speed), i.map_or(40.0, |i| i.head_pitch));
    }

    fn look_with(&mut self, at: V3, turn: f32, tilt: f32) {
        (self.look, self.turn, self.tilt, self.looking) = (at, turn, tilt, 2);
    }

    fn go(&mut self, to: V3, speed: f64) {
        (self.want, self.speed) = (to, speed);
        if self.step != Step::Jumping {
            self.step = Step::Go;
        }
    }
}

/// The mob that this one rides and leads.
fn steers<'a>(e: &Entity, w: &'a World) -> Option<&'a Entity> {
    let v = w.entities.get(e.vehicle?)?;
    (v.riders.first() == Some(&e.id) && mob::of(v).is_some() && !e.tag(EntityTag::NonControllingRider)).then_some(v)
}

fn raided(e: &Entity, w: &World) -> bool {
    crate::raid::band(e).and_then(|b| w.raids.get(b.raid?)).is_some_and(|r| r.is_active())
}

/// Whether doors are no obstacle when planning a way.
fn opens_doors(e: &Entity, w: &World, p: &Plans) -> bool {
    if e.kind == entity::VINDICATOR { w.raids.at(e.block()).is_some() } else { p.doors || e.has_bit(bit::BREAKS_DOORS) }
}

/// Whether a mob may fight somebody at all.
fn may_attack(w: &World, e: &Entity, t: &Entity) -> bool {
    if t.id == e.id || !t.alive() || t.is_dead() || !t.info().is_living() || t.untouchable() || t.kind == entity::GHAST {
        return false;
    }
    if let Some(p) = t.player() {
        return !p.mode.invulnerable() && w.env.difficulty > 0 && !w.allied(e, t);
    }
    if w.allied(e, t) {
        return false;
    }
    // Illagers spare children, and vexes serve them.
    if crate::raid::is_illager(e.kind) && t.kind == entity::VILLAGER && t.is_baby() {
        return false;
    }
    // Tame animals leave those of their owner alone.
    let mine = mob::of(e).and_then(|m| m.owner);
    !(mine.is_some() && mob::of(t).is_some_and(|m| m.owner == mine))
}

/// How well somebody can be noticed.
fn visible(t: &Entity, by: u16) -> f64 {
    let mut n = if t.flags.sneaking { 0.8 } else { 1.0 };
    if t.flags.invisible {
        let worn = Gear::ARMOR.iter().filter(|g| !t.gear(**g).is_empty()).count() as f64 / 4.0;
        n *= 0.7 * worn.max(0.1);
    }
    let head = t.gear(Gear::Head).item;
    let mask = matches!(
        (by, head),
        (entity::SKELETON, item::SKELETON_SKULL)
            | (entity::ZOMBIE, item::ZOMBIE_HEAD)
            | (entity::CREEPER, item::CREEPER_HEAD)
            | (entity::PIGLIN | entity::PIGLIN_BRUTE, item::PIGLIN_HEAD)
    );
    if mask { n * 0.5 } else { n }
}

fn range(e: &Entity) -> f64 {
    let far = e.attr(attr::FOLLOW_RANGE);
    if e.kind == entity::VILLAGER { far.max(48.0) } else { far }
}

/// `TargetingConditions.test` for fights.
fn good_target(c: &mut Ctl, w: &World, e: &Entity, id: i32, far: f64, see: bool) -> bool {
    let Some(t) = w.entities.get(id) else { return false };
    if !may_attack(w, e, t) {
        return false;
    }
    let far = (far * visible(t, e.kind)).max(2.0);
    dist2(e.pos, t.pos) <= far * far && (!see || c.sees(w, e, id))
}

fn hates(e: &Entity, w: &World, t: &Entity) -> bool {
    let all = || w.env.rules.universal_anger && w.env.difficulty > 0 && t.player().is_some_and(|p| !p.mode.invulnerable());
    mob::of(e).is_some_and(|m| m.anger > w.env.game_time && (m.hates == Some(t.uuid) || m.hates.is_none() && all()))
}

/// The closest one that passes the test.
fn nearest(w: &World, e: &Entity, who: &Who, far: V3, mut test: impl FnMut(&Entity) -> bool) -> Option<i32> {
    let eyes = e.eyes();
    let mut best: Option<(f64, i32)> = None;
    let mut look = |o: &Entity| {
        let d = dist2(o.pos, eyes);
        if o.id != e.id && o.alive() && !o.is_dead() && best.is_none_or(|b| d < b.0) && test(o) {
            best = Some((d, o.id));
        }
    };
    match who {
        Who::Player => w.entities.players.iter().filter_map(|p| w.entities.get(*p)).for_each(&mut look),
        Who::Kinds(k) => w.entities.visit(&inflate(e.aabb(), far), |o| {
            if k.contains(&o.kind) {
                look(o);
            }
            true
        }),
        Who::Any => w.entities.visit(&inflate(e.aabb(), far), |o| {
            if o.info().is_living() {
                look(o);
            }
            true
        }),
    }
    best.map(|b| b.1)
}

/// `getLightLevelDependentMagicValue`: how bright a place seems, from 0 to 1.
pub fn brightness(w: &World, p: BlockPos) -> f32 {
    let f = w.raw_brightness(p, w.env.sky_darken()) as f32 / 15.0;
    f / (4.0 - 3.0 * f)
}

/// Mojang's `Enemy`.
pub fn is_enemy(t: &Entity) -> bool {
    t.info().category == "monster" && !super::vehicle::is_horse(t.kind)
}

/// Golems mind being touched by monsters.
pub fn golem_bumped(e: &mut Entity, w: &World, by: i32) {
    if w.entities.get(by).is_some_and(|t| is_enemy(t) && t.kind != entity::CREEPER) && e.rng.next_int_bounded(20) == 0 {
        set_target(e, w, Some(by));
    }
}

pub fn set_target(e: &mut Entity, w: &World, id: Option<i32>) {
    let uuid = id.and_then(|i| w.entities.get(i)).map(|t| t.uuid);
    let angry = grudge::holds(e.kind);
    let more = if angry { e.rng.next_int_bounded(391) as i64 } else { 0 };
    let m = e.m();
    m.target = id;
    if angry && let Some(u) = uuid {
        if m.hates != Some(u) || m.anger <= w.env.game_time {
            m.anger = w.env.game_time + 400 + more;
        }
        m.hates = Some(u);
    }
}

// ---- finding places ----

/// `getHomePosition` and `getHomeRadius`: what holds it near a place.
fn bound(e: &Entity) -> Option<(BlockPos, i32)> {
    let m = mob::of(e)?;
    m.bound.or_else(|| m.home.filter(|_| e.kind == entity::WANDERING_TRADER).map(|h| (h, 16)))
}

/// `isWithinHome`.
fn within_bound(e: &Entity, p: BlockPos) -> bool {
    bound(e).is_none_or(|(h, r)| dist2(h.center(), p.center()) < (r * r) as f64)
}

/// `mobRestricted`: whether it is close enough to mind.
fn near_bound(e: &Entity, (h, r): (BlockPos, i32), wide: f64) -> bool {
    dist2(h.center(), e.pos) < (r as f64 + wide + 1.0).powi(2)
}

/// `checkRestriction`: stays around where it is once it was taken further away.
fn settle_bound(e: &mut Entity, far: i32, slack: i32) {
    let here = e.block();
    if e.m().bound.is_none_or(|(h, r)| r != far || dist2(h.center(), here.center()) >= ((far + slack) as f64).powi(2)) {
        e.m().bound = Some((here, far));
    }
}

/// How much a mob likes a place.
fn likes(e: &Entity, w: &World, p: BlockPos) -> f32 {
    use entity::*;
    let below = || w.get(p.rel(Dir::Down));
    let dark = || brightness(w, p) - 0.5;
    match e.kind {
        HOGLIN => nether::likes_place(e, w, p),
        STRIDER if w.get(p).is_lava() => 10.0,
        STRIDER if e.in_lava() => f32::NEG_INFINITY,
        STRIDER | AXOLOTL | NAUTILUS | ZOMBIE_NAUTILUS | ENDERMAN | PILLAGER | CREAKING | WARDEN => 0.0,
        HAPPY_GHAST if !w.get(p).is_air() => 0.0,
        // Two blocks above the ground.
        HAPPY_GHAST => if below().is_air() && !w.get(p.rel(Dir::Down).rel(Dir::Down)).is_air() { 10.0 } else { 5.0 },
        GUARDIAN | ELDER_GUARDIAN if w.get(p).is_water() => 10.0 + dark(),
        TURTLE if w.get(p).is_water() || below().tag(T::Sand) => 10.0,
        TURTLE => dark(),
        MOOSHROOM => if below().is(block::MYCELIUM) { 10.0 } else { dark() },
        SILVERFISH if more::HOST.iter().any(|h| below().is(h.0)) => 10.0,
        BEE => if w.get(p).is_air() { 10.0 } else { 0.0 },
        _ if mob::of(e).is_some_and(|m| m.is_animal()) => if below().is(block::GRASS_BLOCK) { 10.0 } else { dark() },
        _ if e.info().category == "monster" => -dark(),
        _ => 0.0,
    }
}

/// Picks the best of ten random places. `away` turns them away from a point, or towards it.
fn somewhere(e: &mut Entity, w: &World, wide: i32, high: i32, dry: bool, towards: Option<V3>) -> Option<V3> {
    somewhere_in(e, w, wide, high, dry, towards, std::f32::consts::FRAC_PI_2)
}

/// `getRandomSwimmablePos`: gives up after some tries, wherever that is.
fn swimmable(e: &mut Entity, w: &World, wide: i32, high: i32) -> Option<V3> {
    let mut p = None;
    for _ in 0..11 {
        p = Some(somewhere(e, w, wide, high, false, None)?);
        if p.is_some_and(|p| w.get(block_at(p)).is_water()) {
            break;
        }
    }
    p
}

fn somewhere_in(e: &mut Entity, w: &World, wide: i32, high: i32, dry: bool, towards: Option<V3>, cone: f32) -> Option<V3> {
    let gait = PLANS[e.kind as usize].as_ref().map_or(Gait::Walk, |p| p.gait);
    let mut best: Option<(f32, BlockPos)> = None;
    let home = bound(e);
    let strict = home.is_some_and(|h| near_bound(e, h, wide as f64));
    for _ in 0..10 {
        let mut by = match towards {
            None => {
                let mut r = |n: i32| (e.rng.next_int_bounded(2 * n + 1) - n) as f64;
                [r(wide), r(high), r(wide)]
            }
            Some(d) => {
                let middle = mth::atan2(d[2], d[0]) - std::f32::consts::FRAC_PI_2 as f64;
                let a = middle + ((2.0 * e.rng.next_float() - 1.0) * cone) as f64;
                let far = e.rng.next_double().sqrt() * wide as f64 * std::f32::consts::SQRT_2 as f64;
                let (x, z) = (-far * a.sin(), far * a.cos());
                if x.abs() > wide as f64 || z.abs() > wide as f64 {
                    continue;
                }
                [x.floor(), (e.rng.next_int_bounded(2 * high + 1) - high) as f64, z.floor()]
            }
        };
        if let Some((h, _)) = home.filter(|_| wide > 1) {
            // A little towards home.
            for (a, h) in [(0, h.x), (2, h.z)] {
                let pull = e.rng.next_double() * wide as f64 / 2.0;
                by[a] += if e.pos[a] > h as f64 { -pull } else { pull };
            }
        }
        let mut p = block_at(add(e.pos, by));
        if !w.inside(p.y) || !w.loaded(p) || strict && !within_bound(e, p) {
            continue;
        }
        let stable = match gait {
            Gait::Swim => !w.get(p).solid_render(),
            Gait::Both if w.get(p).is_water() => true,
            Gait::Both => !w.get(p.rel(Dir::Down)).is_air(),
            _ => w.get(p.rel(Dir::Down)).solid_render() || e.kind == entity::STRIDER && w.get(p).is_lava(),
        };
        if !stable {
            continue;
        }
        if dry {
            while p.y < w.high() && w.get(p).solid() {
                p = p.rel(Dir::Up);
            }
            if w.get(p).is_water() {
                continue;
            }
        }
        if path::cost(e.kind, path::way_at(w, p.x, p.y, p.z)) != 0.0 {
            continue;
        }
        let v = likes(e, w, p);
        if v > f32::NEG_INFINITY && best.is_none_or(|b| v > b.0) {
            best = Some((v, p));
        }
    }
    best.map(|(_, p)| [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5])
}

// ---- what plugins ask of mobs ----

fn ctl(e: &mut Entity) -> Option<&mut Ctl> {
    Some(&mut mob::of_mut(e)?.brain.mind.as_mut()?.ctl)
}

/// The way a mob would take, and whether it leads there.
pub fn way_to(e: &mut Entity, w: &World, at: V3) -> Option<(Vec<BlockPos>, bool)> {
    let mut mind = e.m().brain.mind.take()?;
    let old = std::mem::take(&mut mind.ctl.nav);
    let p = mind.ctl.plan(e, w, block_at(at), 1);
    mind.ctl.nav = old;
    e.m().brain.mind = Some(mind);
    p.map(|p| (p.nodes.iter().map(|n| n.0).collect(), p.reached))
}

pub fn walk_to(e: &mut Entity, w: &World, at: V3, speed: f64) -> bool {
    let Some(mut mind) = e.m().brain.mind.take() else { return false };
    let goes = mind.ctl.to(e, w, at, speed);
    e.m().brain.mind = Some(mind);
    goes
}

/// Where it walks right now, and how far along it is.
pub fn way_of(e: &mut Entity) -> Option<(Vec<BlockPos>, usize)> {
    let p = ctl(e)?.nav.path.as_ref().filter(|p| !p.done())?;
    Some((p.nodes.iter().map(|n| n.0).collect(), p.next))
}

fn heads_for(e: &mut Entity) -> Option<BlockPos> {
    ctl(e).filter(|c| !c.idle())?.nav.target
}

pub fn stop(e: &mut Entity) {
    ctl(e).into_iter().for_each(Ctl::halt);
}

pub fn look_there(e: &mut Entity, at: V3, turn: Option<f32>, tilt: Option<f32>) {
    let own = e.info().mob.as_ref().map_or((10.0, 40.0), |i| (i.head_speed, i.head_pitch));
    ctl(e).into_iter().for_each(|c| c.look_with(at, turn.unwrap_or(own.0), tilt.unwrap_or(own.1)));
}

pub fn hop_now(e: &mut Entity) {
    ctl(e).into_iter().for_each(|c| c.jump = true);
}

// ---- walking a path ----

impl Ctl {
    fn idle(&self) -> bool {
        self.nav.path.as_ref().is_none_or(Path::done)
    }

    fn halt(&mut self) {
        self.nav.path = None;
    }

    fn can_plan(&self, e: &Entity, gait: Gait) -> bool {
        let wet = e.in_water() || e.in_lava();
        match gait {
            Gait::Swim => wet,
            Gait::Walk => e.on_ground || wet || e.vehicle.is_some(),
            Gait::Fly | Gait::Both => true,
        }
    }

    /// Works out a way without taking it yet.
    fn plan(&mut self, e: &Entity, w: &World, to: BlockPos, reach: i32) -> Option<Path> {
        let e = steers(e, w).unwrap_or(e);
        let plans = PLANS[e.kind as usize].as_ref()?;
        if e.pos[1] < w.low() as f64 || !self.can_plan(e, plans.gait) || !w.loaded(to) {
            return None;
        }
        if let Some(p) = self.nav.path.as_ref().filter(|p| !p.done())
            && self.nav.target == Some(to)
        {
            return Some(p.clone());
        }
        let to = if plans.gait == Gait::Walk { surface(w, to) } else { to };
        let l = e.living.as_ref()?;
        let bold = mob::of(e).and_then(|m| m.target).map_or(0, |_| {
            (l.health - e.attr(attr::MAX_HEALTH) as f32 * 0.33) as i32 - (3 - w.env.difficulty) * 4
        });
        let max_fall = (e.attr(attr::SAFE_FALL_DISTANCE) as i32).max(3) + bold.max(0);
        let walker = Walker { e, gait: plans.gait, floats: plans.floats, opens_doors: opens_doors(e, w, plans), max_fall };
        let p = path::find(w, &walker, to, reach, range(e) as f32)?;
        self.nav.target = Some(to);
        self.nav.reach = reach;
        (self.nav.node, self.nav.waited, self.nav.limit) = (None, 0, 0.0);
        Some(p)
    }

    fn follow(&mut self, e: &Entity, w: &World, p: Option<Path>, speed: f64) -> bool {
        let e = steers(e, w).unwrap_or(e);
        let Some(p) = p else {
            self.nav.path = None;
            return false;
        };
        let new = self.nav.path.as_ref().is_none_or(|o| o.nodes != p.nodes);
        if new {
            self.nav.path = Some(p);
        }
        if self.idle() {
            return false;
        }
        if self.shade && !w.sees_sky(block_at([e.pos[0], e.pos[1] + 0.5, e.pos[2]]))
            && let Some(p) = &mut self.nav.path
            && let Some(i) = p.nodes.iter().position(|n| w.sees_sky(n.0))
        {
            p.nodes.truncate(i);
        }
        if self.nav.path.as_ref().is_none_or(|p| p.nodes.is_empty()) {
            return false;
        }
        self.nav.speed = speed;
        if new {
            (self.nav.checked, self.nav.checked_at) = (self.nav.tick, e.pos);
        }
        true
    }

    fn to(&mut self, e: &Entity, w: &World, at: V3, speed: f64) -> bool {
        let p = self.plan(e, w, block_at(at), 1);
        self.follow(e, w, p, speed)
    }

    fn to_entity(&mut self, e: &Entity, w: &World, id: i32, reach: i32, speed: f64) -> bool {
        let Some(at) = w.entities.get(id).map(Entity::block) else { return false };
        match self.plan(e, w, at, reach) {
            None => false,
            p => self.follow(e, w, p, speed),
        }
    }

    fn tick_nav(&mut self, e: &mut Entity, w: &mut World) {
        let Some(plans) = PLANS[e.kind as usize].as_ref() else { return };
        self.nav.tick += 1;
        if let Some(p) = self.nav.path.as_ref().filter(|p| !p.done()) {
            // Someone changed a block along the way.
            let end = p.end().unwrap_or_default();
            let mid = scale(add([end.x as f64, end.y as f64, end.z as f64], e.pos), 0.5);
            let left = (p.nodes.len() - p.next) as f64;
            self.nav.stale |= w.path_news.iter().any(|q| dist2(q.center(), mid) < left * left);
        }
        if self.nav.stale && w.env.game_time - self.nav.remade > 20 && self.can_plan(e, plans.gait) {
            self.nav.stale = false;
            if let Some(t) = self.nav.target {
                self.nav.path = None;
                self.nav.path = self.plan(e, w, t, self.nav.reach);
                self.nav.remade = w.env.game_time;
            }
        }
        if self.idle() {
            return;
        }
        if self.can_plan(e, plans.gait) {
            self.advance(e, w);
        } else if let Some(p) = &mut self.nav.path {
            let n = p.nodes[p.next].0;
            let b = e.block();
            if e.pos[1] > n.y as f64 && !e.on_ground && b.x == n.x && b.z == n.z {
                p.next += 1;
                (self.nav.checked, self.nav.checked_at) = (self.nav.tick, e.pos);
            }
        }
        if plans.doors && (e.kind != entity::VINDICATOR || raided(e, w)) {
            self.doors(e, w);
        }
        if let Some(p) = self.nav.path.as_ref().filter(|p| !p.done()) {
            let at = node_pos(e, p.nodes[p.next].0);
            let q = block_at(at);
            let y = if plans.gait != Gait::Walk || w.get(q.rel(Dir::Down)).is_air() { at[1] } else { path::floor_level(w, q) };
            self.go([at[0], y, at[2]], self.nav.speed);
            if e.kind == entity::RABBIT {
                self.heed(e);
            }
        }
    }

    /// Opens doors ahead and closes them behind.
    fn doors(&mut self, e: &Entity, w: &mut World) {
        let wooden = |w: &World, p: BlockPos| {
            let s = w.get(p);
            matches!(s.kind(), Kind::DoorBlock | Kind::WeatheringCopperDoorBlock) && !s.is(block::IRON_DOOR)
        };
        if let Some(d) = self.nav.door
            && dist2(d.center(), e.pos) > 4.0
        {
            if wooden(w, d) && w.get(d).on(Prop::Open) {
                crate::blocks::redstone::set_door(w, d, false);
            }
            self.nav.door = None;
        }
        let Some(p) = &self.nav.path else { return };
        let near = [p.next.checked_sub(1), Some(p.next)].into_iter().flatten().filter_map(|i| p.nodes.get(i)).map(|n| n.0);
        for q in near.collect::<Vec<_>>() {
            if wooden(w, q) && !w.get(q).on(Prop::Open) && dist2(q.center(), e.pos) < 2.25 {
                crate::blocks::redstone::set_door(w, q, true);
                self.nav.door = Some(q);
            }
        }
    }

    fn advance(&mut self, e: &Entity, w: &World) {
        let Some(p) = &mut self.nav.path else { return };
        let (n, way) = p.nodes[p.next];
        let near = if e.width > 0.75 { e.width / 2.0 } else { 0.75 - e.width / 2.0 } as f64;
        let d = [(e.pos[0] - n.x as f64 - 0.5).abs(), (e.pos[1] - n.y as f64).abs(), (e.pos[2] - n.z as f64 - 0.5).abs()];
        let swims = PLANS[e.kind as usize].as_ref().is_some_and(|p| p.gait == Gait::Swim);
        let there = d[0] < near && d[2] < near && d[1] < if swims { 0.5 } else { 1.0 };
        let careful = [Way::FireNear, Way::DamagingNear, Way::WalkableDoor].iter().any(|w| *w as u8 == way);
        if there || !careful && cuts_corner(e, w, p) {
            p.next += 1;
            (self.nav.checked, self.nav.checked_at) = (self.nav.tick, e.pos);
        }
        self.unstick(e, w);
    }

    /// Gives up when nothing moves any more.
    fn unstick(&mut self, e: &Entity, w: &World) {
        let speed = e.living.as_ref().map_or(0.0, |l| l.speed);
        let n = &mut self.nav;
        if n.tick - n.checked > 100 {
            let f = if speed >= 1.0 { speed } else { speed * speed };
            let least = (f * 25.0) as f64;
            if dist2(e.pos, n.checked_at) < least * least {
                n.path = None;
            }
            (n.checked, n.checked_at) = (n.tick, e.pos);
        }
        if let Some(p) = n.path.as_ref().filter(|p| !p.done()) {
            let at = p.nodes[p.next].0;
            let now = w.env.game_time;
            if n.node == Some(at) {
                n.waited += now - n.last;
            } else {
                n.node = Some(at);
                let far = dist2(e.pos, [at.x as f64 + 0.5, at.y as f64, at.z as f64 + 0.5]).sqrt();
                n.limit = if speed > 0.0 { far / speed as f64 * 20.0 } else { 0.0 };
            }
            if n.limit > 0.0 && n.waited as f64 > n.limit * 3.0 {
                (n.node, n.waited, n.limit) = (None, 0, 0.0);
                n.path = None;
            }
            n.last = now;
        }
    }
}

fn node_pos(e: &Entity, n: BlockPos) -> V3 {
    let half = (e.width + 1.0).floor() as f64 * 0.5;
    [n.x as f64 + half, n.y as f64, n.z as f64 + half]
}

/// `shouldTargetNextNodeInDirection`.
fn cuts_corner(e: &Entity, w: &World, p: &Path) -> bool {
    let Some(next) = p.nodes.get(p.next + 1) else { return false };
    let gait = PLANS[e.kind as usize].as_ref().map_or(Gait::Walk, |p| p.gait);
    // Swimmers go by their middle.
    let me = if matches!(gait, Gait::Swim | Gait::Both) { [e.pos[0], e.pos[1] + e.height as f64 * 0.5, e.pos[2]] } else { e.pos };
    let bottom = |n: BlockPos| [n.x as f64 + 0.5, n.y as f64, n.z as f64 + 0.5];
    let cur = bottom(p.nodes[p.next].0);
    if dist2(me, cur) >= 4.0 {
        return false;
    }
    if matches!(gait, Gait::Swim | Gait::Fly) || gait == Gait::Both && (e.in_water() || e.in_lava()) {
        let to = node_pos(e, p.nodes[p.next].0);
        let to = [to[0], to[1] + e.height as f64 * 0.5, to[2]];
        if w.trace(me, to, Aim::Solid, Mover3::of(e)).is_none() {
            return true;
        }
    }
    let (a, b) = (sub(cur, me), sub(bottom(next.0), me));
    let (da, db) = (crate::geo::len2(a), crate::geo::len2(b));
    (db < da || da < 0.5) && crate::geo::dot(unit(a), unit(b)) < 0.0
}

/// Moves a goal in the air or in a wall to the ground.
fn surface(w: &World, mut p: BlockPos) -> BlockPos {
    if w.get(p).is_air() {
        let mut q = p.rel(Dir::Down);
        while q.y >= w.low() && w.get(q).is_air() {
            q = q.rel(Dir::Down);
        }
        if q.y >= w.low() {
            return q.rel(Dir::Up);
        }
        q = BlockPos::new(p.x, p.y + 1, p.z);
        while q.y < w.high() && w.get(q).is_air() {
            q = q.rel(Dir::Up);
        }
        p = q;
    }
    while p.y < w.high() && w.get(p).solid() {
        p = p.rel(Dir::Up);
    }
    p
}

// ---- moving the body ----

fn turn_to(a: f32, b: f32, most: f32) -> f32 {
    a + wrap_degrees(b - a).clamp(-most, most)
}

fn turn_wrapped(a: f32, b: f32, most: f32) -> f32 {
    let r = turn_to(a, b, most);
    if r < 0.0 { r + 360.0 } else if r > 360.0 { r - 360.0 } else { r }
}

fn yaw_of(x: f64, z: f64) -> f32 {
    (mth::atan2(z, x) * (180.0f32 / std::f32::consts::PI) as f64) as f32 - 90.0
}

/// `Mth.rotateIfNecessary`.
fn within(a: f32, b: f32, most: f32) -> f32 {
    b - wrap_degrees(b - a).clamp(-most, most)
}

fn set_speed(e: &mut Entity, v: f32) {
    if let Some(l) = &mut e.living {
        l.speed = v;
        l.input[2] = v as f64;
    }
}

fn face(e: &mut Entity, at: V3, turn: f32, tilt: f32) {
    let d = sub(at, e.eyes());
    let flat = flat2(d).sqrt();
    let pitch = -(mth::atan2(d[1], flat) * (180.0f32 / std::f32::consts::PI) as f64) as f32;
    e.pitch = turn_wrapped(e.pitch, pitch, tilt);
    e.yaw = turn_wrapped(e.yaw, yaw_of(d[0], d[2]), turn);
}

impl Ctl {
    fn tick_move(&mut self, e: &mut Entity, w: &World) {
        use entity::*;
        match e.kind {
            SLIME | MAGMA_CUBE | SULFUR_CUBE => return self.move_cube(e),
            GHAST => return self.push_ghost(e, w, false),
            HAPPY_GHAST if !e.is_baby() => return self.move_glad(e, w),
            VEX => return self.move_vex(e, w),
            PHANTOM => return self.move_phantom(e),
            COD | SALMON | PUFFERFISH | TROPICAL_FISH => return self.move_fish(e),
            GUARDIAN | ELDER_GUARDIAN => return self.move_guardian(e),
            _ if swims_smoothly(e.kind) => return self.move_smooth(e),
            RABBIT => self.pace_hops(e),
            DROWNED => {
                if self.move_drowned(e, w) {
                    return;
                }
            }
            // Slides on for a while.
            PANDA if !habits::is_free(e, w) => return,
            TURTLE => return self.move_turtle(e),
            _ => {}
        }
        let flies = PLANS[e.kind as usize].as_ref().is_some_and(|p| p.gait == Gait::Fly);
        let speed = (self.speed * e.attr(attr::MOVEMENT_SPEED)) as f32;
        match self.step {
            Step::Strafe => {
                let s = (0.25 * e.attr(attr::MOVEMENT_SPEED)) as f32;
                let (f, r) = self.strafe;
                let far = (f * f + r * r).sqrt().max(1.0);
                let (a, b) = (f * s / far, r * s / far);
                let yaw = (e.yaw * (std::f32::consts::PI / 180.0)) as f64;
                let (sin, cos) = (mth::sin(yaw), mth::cos(yaw));
                let to = block_at([e.pos[0] + (a * cos - b * sin) as f64, e.pos[1], e.pos[2] + (b * cos + a * sin) as f64]);
                if path::way_at(w, to.x, to.y, to.z) != Way::Walkable {
                    self.strafe = (1.0, 0.0);
                }
                set_speed(e, s);
                if let Some(l) = &mut e.living {
                    l.input = [self.strafe.1 as f64, 0.0, self.strafe.0 as f64];
                }
                self.step = Step::Wait;
            }
            Step::Go => {
                self.step = Step::Wait;
                let d = sub(self.want, e.pos);
                if flies {
                    e.flags.no_gravity = true;
                }
                if crate::geo::len2(d) < 2.5000003e-7f32 as f64 {
                    if let Some(l) = &mut e.living {
                        l.input = [0.0; 3];
                    }
                    return;
                }
                if !self.held {
                    e.yaw = turn_wrapped(e.yaw, yaw_of(d[0], d[2]), 90.0);
                }
                if flies {
                    let a = if e.on_ground { attr::MOVEMENT_SPEED } else { attr::FLYING_SPEED };
                    let speed = (self.speed * e.attr(a)) as f32;
                    set_speed(e, speed);
                    if let Some(l) = &mut e.living {
                        l.input[1] = if d[1] > 0.0 { speed } else { -speed } as f64;
                    }
                    return;
                }
                set_speed(e, speed);
                let p = e.block();
                let s = w.get(p);
                let top = s.collision().iter().map(|b| b[4]).fold(-1.0, f64::max);
                let climb = d[1] > e.step_height() as f64 && flat2(d) < (e.width as f64).max(1.0);
                let stuck = top >= 0.0 && e.pos[1] < top + p.y as f64 && !s.tag(T::Doors) && !s.tag(T::Fences);
                if climb || stuck {
                    self.jump = true;
                    self.step = Step::Jumping;
                }
            }
            Step::Jumping => {
                set_speed(e, speed);
                if e.on_ground || e.in_water() || e.in_lava() {
                    self.step = Step::Wait;
                }
            }
            Step::Wait => {
                if let Some(l) = &mut e.living {
                    l.input = [0.0; 3];
                }
                if flies {
                    e.flags.no_gravity = e.kind == entity::ALLAY;
                }
            }
        }
    }

    /// `RabbitMoveControl.setWantedPosition`.
    fn heed(&mut self, e: &Entity) {
        if e.in_water() {
            self.speed = 1.5;
        }
        if self.speed > 0.0 {
            self.leap.next = self.speed;
        }
    }

    fn hop_at(&mut self, e: &Entity, speed: f64) {
        self.nav.speed = speed;
        self.go(self.want, speed);
        self.heed(e);
    }

    /// Rabbits only get ahead while they are in the air.
    fn pace_hops(&mut self, e: &Entity) {
        if e.on_ground && !self.leap.leaping && !self.jump {
            self.hop_at(e, 0.0);
        } else if matches!(self.step, Step::Go | Step::Jumping) {
            self.hop_at(e, self.leap.next);
        }
    }

    fn start_hop(&mut self, e: &mut Entity, w: &mut World) {
        self.leap = Hops { done: 0, length: 15, leaping: true, ..std::mem::take(&mut self.leap) };
        let pitch = (e.spread() * 0.2 + 1.0) * 0.8;
        e.sound(w, sound::ENTITY_RABBIT_JUMP, 1.0, pitch);
    }

    /// `Rabbit.customServerAiStep`.
    fn tick_hops(&mut self, e: &mut Entity, w: &mut World) {
        self.leap.rest = (self.leap.rest - 1).max(0);
        if e.on_ground {
            if !self.leap.stood {
                self.leap.leaping = false;
                self.leap.rest = if self.speed < 2.2 { 10 } else { 3 };
            }
            let mut sprang = false;
            if e.m().look == mob::KILLER
                && self.leap.rest == 0
                && let Some(t) = alive(w, e.m().target).map(|t| t.pos).filter(|t| dist2(*t, e.pos) < 16.0)
            {
                e.yaw = yaw_of(t[0] - e.pos[0], t[2] - e.pos[2]);
                self.go(t, self.speed);
                self.heed(e);
                self.start_hop(e, w);
                sprang = true;
            }
            if !self.jump && !sprang && self.step == Step::Go && self.leap.rest == 0 {
                let to = self.nav.path.as_ref().filter(|p| !p.done()).map_or(self.want, |p| node_pos(e, p.nodes[p.next].0));
                e.yaw = yaw_of(to[0] - e.pos[0], to[2] - e.pos[2]);
                self.start_hop(e, w);
            }
        }
        self.leap.stood = e.on_ground;
    }

    fn move_cube(&mut self, e: &mut Entity) {
        e.yaw = turn_wrapped(e.yaw, self.face, 90.0);
        e.head = e.yaw;
        if let Some(l) = &mut e.living {
            l.body_yaw = e.yaw;
        }
        if self.step != Step::Go {
            if let Some(l) = &mut e.living {
                l.input = [0.0; 3];
            }
            return;
        }
        self.step = Step::Wait;
        let speed = (self.speed * e.attr(attr::MOVEMENT_SPEED)) as f32;
        if !e.on_ground {
            return set_speed(e, speed);
        }
        self.hop -= 1;
        if self.hop >= 0 {
            return set_speed(e, 0.0);
        }
        set_speed(e, speed);
        self.hop = e.rng.next_int_bounded(20) + 10;
        if e.kind == entity::MAGMA_CUBE {
            self.hop *= 4;
        }
        if self.fierce {
            self.hop /= 3;
        }
        self.jump = true;
        self.sings = true;
    }

    fn move_fish(&mut self, e: &mut Entity) {
        if e.water.eyes {
            e.vel[1] += 0.005;
        }
        if self.step != Step::Go || self.idle() {
            return set_speed(e, 0.0);
        }
        let want = (self.speed * e.attr(attr::MOVEMENT_SPEED)) as f32;
        let now = e.living.as_ref().map_or(0.0, |l| l.speed);
        let speed = now + 0.125 * (want - now);
        set_speed(e, speed);
        let d = sub(self.want, e.pos);
        if d[1] != 0.0 {
            e.vel[1] += speed as f64 * (d[1] / len(d)) * 0.1;
        }
        if d[0] != 0.0 || d[2] != 0.0 {
            e.yaw = turn_wrapped(e.yaw, yaw_of(d[0], d[2]), 90.0);
            if let Some(l) = &mut e.living {
                l.body_yaw = e.yaw;
            }
        }
    }

    /// `SmoothSwimmingMoveControl`: it tilts its body to where it swims.
    fn move_smooth(&mut self, e: &mut Entity) {
        // Its speed in the water and on land, and whether it is held up.
        let (wet, dry, held) = match e.kind {
            entity::AXOLOTL => (0.1f32, 0.5f32, false),
            entity::NAUTILUS | entity::ZOMBIE_NAUTILUS => (0.011, 0.0, true),
            _ => (0.02, 0.1, true),
        };
        if e.kind == entity::AXOLOTL && wild::of(e).is_some_and(|w| w.danger > 0) && e.in_water() {
            return;
        }
        let swims = e.in_water();
        if held && swims {
            e.vel[1] += 0.005;
        }
        if self.step != Step::Go || self.idle() {
            if let Some(l) = &mut e.living {
                (l.speed, l.input) = (0.0, [0.0; 3]);
            }
            return;
        }
        let d = sub(self.want, e.pos);
        if crate::geo::len2(d) < 2.5000003e-7f32 as f64 {
            if let Some(l) = &mut e.living {
                l.input[2] = 0.0;
            }
            return;
        }
        let to = yaw_of(d[0], d[2]);
        e.yaw = turn_wrapped(e.yaw, to, 10.0);
        e.head = e.yaw;
        if let Some(l) = &mut e.living {
            l.body_yaw = e.yaw;
        }
        let speed = (self.speed * e.attr(attr::MOVEMENT_SPEED)) as f32;
        if !swims {
            let left = crate::player::wrap_degrees(e.yaw - to).abs();
            return set_speed(e, speed * dry * (1.0 - ((left - 10.0) / 50.0).clamp(0.0, 1.0)));
        }
        let flat = flat2(d).sqrt();
        if d[1].abs() > 1e-5f32 as f64 || flat > 1e-5f32 as f64 {
            let pitch = (-(mth::atan2(d[1], flat) * (180.0f32 / std::f32::consts::PI) as f64) as f32).clamp(-85.0, 85.0);
            e.pitch = turn_to(e.pitch, pitch, 5.0);
        }
        let a = (e.pitch * (std::f32::consts::PI / 180.0)) as f64;
        let (sin, cos) = (mth::sin(a), mth::cos(a));
        if let Some(l) = &mut e.living {
            l.speed = speed * wet;
            l.input = [l.input[0], (-sin * speed) as f64, (cos * speed) as f64];
        }
    }

    /// `TurtleMoveControl`: slow on land, and in the water once it is far from home.
    fn move_turtle(&mut self, e: &mut Entity) {
        let now = e.living.as_ref().map_or(0.0, |l| l.speed);
        let mut speed = now;
        if e.in_water() {
            e.vel[1] += 0.005;
            if e.m().home.is_none_or(|h| dist2(h.center(), e.pos) >= 256.0) {
                speed = (speed / 2.0).max(0.08);
            }
            if e.is_baby() {
                speed = (speed / 3.0).max(0.06);
            }
        } else if e.on_ground {
            speed = (speed / 2.0).max(0.06);
        }
        if self.step != Step::Go || self.idle() {
            return set_speed(e, 0.0);
        }
        let d = sub(self.want, e.pos);
        let far = len(d);
        if far < 1e-5f32 as f64 {
            return set_speed(e, 0.0);
        }
        e.yaw = turn_wrapped(e.yaw, yaw_of(d[0], d[2]), 90.0);
        let want = (self.speed * e.attr(attr::MOVEMENT_SPEED)) as f32;
        speed += 0.125 * (want - speed);
        set_speed(e, speed);
        if let Some(l) = &mut e.living {
            l.body_yaw = e.yaw;
        }
        e.vel[1] += speed as f64 * (d[1] / far) * 0.1;
    }

    /// `GuardianMoveControl`: it wriggles, and looks to where it swims.
    fn move_guardian(&mut self, e: &mut Entity) {
        if self.step != Step::Go || self.idle() {
            return set_speed(e, 0.0);
        }
        let d = sub(self.want, e.pos);
        let far = len(d);
        let dir = scale(d, 1.0 / far);
        e.yaw = turn_wrapped(e.yaw, yaw_of(d[0], d[2]), 90.0);
        let want = (self.speed * e.attr(attr::MOVEMENT_SPEED)) as f32;
        let now = e.living.as_ref().map_or(0.0, |l| l.speed);
        let speed = now + 0.125 * (want - now);
        set_speed(e, speed);
        if let Some(l) = &mut e.living {
            l.body_yaw = e.yaw;
        }
        let beat = (e.ticks + e.id) as f64;
        let push = (beat * 0.5).sin() * 0.05;
        let (sin, cos) = ((e.yaw * (std::f32::consts::PI / 180.0)) as f64).sin_cos();
        let lift = (beat * 0.75).sin() * 0.05;
        e.vel = add(e.vel, [push * cos, lift * (sin + cos) * 0.25 + speed as f64 * dir[1] * 0.1, push * sin]);
        // The height is divided twice, as in the original.
        let ahead = add(e.eyes(), [dir[0] * 2.0, dir[1] / far, dir[2] * 2.0]);
        let old = if self.looking > 0 { self.look } else { ahead };
        self.look_with(add(old, scale(sub(ahead, old), 0.125)), 10.0, 40.0);
    }

    /// `SmoothSwimmingLookControl`: the tilt stays, and the body follows a head that turns too far.
    fn look_smooth(&mut self, e: &mut Entity) {
        if e.kind == entity::AXOLOTL && wild::of(e).is_some_and(|w| w.danger > 0) && e.in_water() {
            return;
        }
        let body = e.living.as_ref().map_or(e.yaw, |l| l.body_yaw);
        if self.looking > 0 {
            self.looking -= 1;
            let d = sub(self.look, e.eyes());
            let flat = flat2(d).sqrt();
            if d[0].abs() > 1e-5 || d[2].abs() > 1e-5 {
                e.head = turn_to(e.head, yaw_of(d[0], d[2]) + 20.0, self.turn);
            }
            if d[1].abs() > 1e-5 || flat > 1e-5 {
                let pitch = -(mth::atan2(d[1], flat) * (180.0f32 / std::f32::consts::PI) as f64) as f32;
                e.pitch = turn_to(e.pitch, pitch + 10.0, self.tilt);
            }
        } else {
            if self.idle() {
                e.pitch = turn_to(e.pitch, 0.0, 5.0);
            }
            e.head = turn_to(e.head, body, self.turn);
        }
        let free = if e.kind == entity::AXOLOTL { 20.0 } else { 10.0 };
        let off = crate::player::wrap_degrees(e.head - body);
        if let Some(l) = &mut e.living && off.abs() > free {
            l.body_yaw += if off < 0.0 { -4.0 } else { 4.0 };
        }
    }

    fn tick_look(&mut self, e: &mut Entity) {
        if e.kind == entity::HAPPY_GHAST && !e.is_baby() {
            return self.look_glad(e);
        }
        if e.kind != entity::FROG && swims_smoothly(e.kind) {
            return self.look_smooth(e);
        }
        if matches!(e.kind, entity::SLIME | entity::MAGMA_CUBE | entity::SULFUR_CUBE | entity::SQUID | entity::GLOW_SQUID | entity::PHANTOM) {
            return;
        }
        let body = e.living.as_ref().map_or(e.yaw, |l| l.body_yaw);
        e.pitch = 0.0;
        if self.looking > 0 {
            self.looking -= 1;
            let d = sub(self.look, e.eyes());
            if e.kind == entity::SHULKER {
                if let Some(y) = shulker::yaw_to(e, d) {
                    e.head = turn_to(e.head, y, self.turn);
                }
                return;
            }
            if d[0].abs() > 1e-5 || d[2].abs() > 1e-5 {
                e.head = turn_to(e.head, yaw_of(d[0], d[2]), self.turn);
            }
            let flat = flat2(d).sqrt();
            if d[1].abs() > 1e-5 || flat > 1e-5 {
                let pitch = -(mth::atan2(d[1], flat) * (180.0f32 / std::f32::consts::PI) as f64) as f32;
                e.pitch = turn_to(e.pitch, pitch, self.tilt);
            }
        } else {
            e.head = turn_to(e.head, body, 10.0);
        }
        if !self.idle() {
            e.head = within(e.head, body, neck(e));
        }
    }

    /// `BodyRotationControl.clientTick`.
    fn tick_body(&mut self, e: &mut Entity) {
        if e.kind == entity::SHULKER {
            return;
        }
        let d = sub(e.pos, e.old);
        let (yaw, neck) = (e.yaw, neck(e));
        let loaded = !e.riders.is_empty();
        let head = e.head;
        let phantom = e.kind == entity::PHANTOM;
        let Some(l) = &mut e.living else { return };
        if phantom {
            e.head = std::mem::replace(&mut l.body_yaw, yaw);
            return;
        }
        if flat2(d) > 2.5000003e-7f32 as f64 {
            l.body_yaw = yaw;
            e.head = within(head, yaw, neck);
            (self.steady_head, self.steady) = (e.head, 0);
        } else if !loaded {
            if (head - self.steady_head).abs() > 15.0 {
                (self.steady_head, self.steady) = (head, 0);
                l.body_yaw = within(l.body_yaw, head, neck);
            } else {
                self.steady += 1;
                if self.steady > 10 {
                    let f = ((self.steady - 10) as f32 / 10.0).clamp(0.0, 1.0);
                    l.body_yaw = within(l.body_yaw, head, neck * (1.0 - f));
                }
            }
        }
    }
}

fn swims_smoothly(kind: u16) -> bool {
    use entity::*;
    matches!(kind, DOLPHIN | TADPOLE | FROG | AXOLOTL | NAUTILUS | ZOMBIE_NAUTILUS)
}

fn neck(e: &Entity) -> f32 {
    e.info().mob.as_ref().map_or(75.0, |m| m.head_yaw)
}

/// `Rabbit.getJumpPower` as a share of the usual, and whether the jump itself has to push it forward.
pub fn hop_power(e: &Entity) -> (f32, bool) {
    let Some(c) = mob::of(e).and_then(|m| m.brain.mind.as_ref()).map(|m| &m.ctl) else { return (1.0, false) };
    let step = c.nav.path.as_ref().filter(|p| !p.done()).is_some_and(|p| p.nodes[p.next].0.y as f64 > e.pos[1] + 0.5);
    let high = step || e.hit_wall || c.leap.leaping && c.want[1] > e.pos[1] + 0.5;
    (if high { 0.5 } else if c.speed <= 0.6 { 0.2 } else { 0.3f32 } / 0.42, c.speed > 0.0)
}

/// `Rabbit.aiStep` after everything else: how long a hop lasts.
pub fn end_hop(e: &mut Entity) {
    let Some(m) = &mut e.m().brain.mind else { return };
    let h = &mut m.ctl.leap;
    if h.done != h.length {
        h.done += 1;
    } else if h.length != 0 {
        (h.done, h.length, h.leaping) = (0, 0, false);
    }
}

/// Movement of those who do not walk or swim like the rest. False if the usual way applies.
pub fn drift(e: &mut Entity, w: &mut World, input: V3) -> bool {
    use entity::*;
    let push = |e: &mut Entity, speed: f32| e.vel = add(e.vel, super::physics::input_vector(input, speed, e.yaw));
    let hunts = mob::of(e).is_some_and(|m| m.target.is_some());
    match e.kind {
        SQUID | GLOW_SQUID => {
            e.travel(w, Mover::Own, e.vel);
            true
        }
        DROWNED if e.water.eyes && e.in_water() && habits::likes_to_swim(e, w) => {
            push(e, 0.01);
            e.travel(w, Mover::Own, e.vel);
            e.vel = scale(e.vel, 0.9);
            true
        }
        GHAST | PHANTOM | HAPPY_GHAST | ALLAY => {
            let drag = if e.in_lava() { 0.5f32 } else if e.in_water() { 0.8 } else { 0.91 };
            let speed = match e.kind {
                HAPPY_GHAST => e.attr(attr::FLYING_SPEED) as f32 * 5.0 / 3.0,
                _ if drag != 0.91 => 0.02,
                PHANTOM => 0.2,
                ALLAY => e.living.as_ref().map_or(0.0, |l| l.speed),
                _ => 0.02,
            };
            push(e, speed);
            e.travel(w, Mover::Own, e.vel);
            e.vel = scale(e.vel, drag as f64);
            true
        }
        COD | SALMON | PUFFERFISH | TROPICAL_FISH | DOLPHIN | GUARDIAN | ELDER_GUARDIAN | TADPOLE | FROG | TURTLE | AXOLOTL | NAUTILUS | ZOMBIE_NAUTILUS if e.in_water() => {
            let speed = match e.kind {
                GUARDIAN | ELDER_GUARDIAN | TURTLE => 0.1,
                COD | SALMON | PUFFERFISH | TROPICAL_FISH => 0.01,
                _ => e.living.as_ref().map_or(0.0, |l| l.speed),
            };
            push(e, speed);
            e.travel(w, Mover::Own, e.vel);
            e.vel = scale(e.vel, 0.9);
            let sinks = match e.kind {
                FROG | AXOLOTL | NAUTILUS | ZOMBIE_NAUTILUS => false,
                GUARDIAN | ELDER_GUARDIAN => !hunts && e.living.as_ref().is_none_or(|l| l.speed == 0.0),
                _ => !hunts,
            };
            if sinks {
                e.vel[1] -= 0.005;
            }
            true
        }
        _ => false,
    }
}

// ---- goals ----

/// Tools every goal works with.
struct Turn<'a> {
    c: &'a mut Ctl,
    e: &'a mut Entity,
    w: &'a mut World,
}

impl Turn<'_> {
    fn target(&mut self) -> Option<i32> {
        let id = self.e.m().target;
        alive(self.w, id).map(|t| t.id)
    }

    fn far(&self, id: i32) -> f64 {
        self.w.entities.get(id).map_or(f64::MAX, |t| dist2(self.e.pos, t.pos))
    }

    fn eyes_of(&self, id: i32) -> V3 {
        self.w.entities.get(id).map_or([0.0; 3], Entity::eyes)
    }

    fn watch(&mut self, id: i32, turn: f32, tilt: f32) {
        let at = self.eyes_of(id);
        self.c.look_with(at, turn, tilt);
    }

    fn chance(&mut self, n: i32) -> bool {
        n <= 1 || self.e.rng.next_int_bounded(n) == 0
    }

    /// `getTargetSwimPos`: a place close by, and from there as far on in the same direction as there is water.
    fn farther_water(&mut self) -> Option<V3> {
        let mut good: Option<V3> = None;
        for (wide, high) in [(1, 1), (3, 3), (5, 5), (6, 5), (7, 7), (10, 7)] {
            let p = match good {
                None => swimmable(self.e, self.w, wide, high)?,
                Some(g) => {
                    let d = unit(sub(g, self.e.pos));
                    add(self.e.pos, [d[0] * wide as f64, d[1] * high as f64, d[2] * wide as f64])
                }
            };
            let q = block_at(p);
            if !self.w.loaded(q) || !self.w.get(q).has_fluid() {
                break;
            }
            good = Some(p);
        }
        good
    }

    fn stroll_to(&mut self, dry: Option<f32>) -> Option<V3> {
        let (e, w) = (&mut *self.e, &*self.w);
        match dry {
            Some(_) if e.in_water() => somewhere(e, w, 15, 7, true, None).or_else(|| somewhere(e, w, 10, 7, false, None)),
            Some(chance) if e.rng.next_float() >= chance => somewhere(e, w, 10, 7, true, None),
            _ => somewhere(e, w, 10, 7, false, None),
        }
    }

    /// Blocks between it and another, along the axes.
    fn steps_to(&self, id: i32) -> i32 {
        let Some(o) = self.w.entities.get(id) else { return 0 };
        let (a, b) = (self.e.block(), o.block());
        (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs()
    }

    fn driven(&self) -> bool {
        super::vehicle::driver(self.e, self.w).is_some()
    }

    fn tempter(&mut self) -> Option<i32> {
        let far = self.e.attr(attr::TEMPT_RANGE);
        let e = &*self.e;
        let food = &e.info().mob.as_ref()?.food;
        let (cube, young) = (e.kind == entity::SULFUR_CUBE, e.is_baby());
        nearest(self.w, e, &Who::Player, [0.0; 3], |p| {
            let bare = e.kind == entity::HAPPY_GHAST && !young && e.gear(Gear::Body).is_empty();
            let wants = |s: &Stack| match (cube, young) {
                _ if bare => s.tag(ItemTag::HappyGhastTemptItems),
                (true, true) => s.tag(ItemTag::SulfurCubeFood),
                (true, _) => sulfur::edible(s),
                _ => food.contains(&s.item),
            };
            dist2(p.pos, e.pos) < far * far && !p.is_spectator() && (wants(p.gear(Gear::Hand)) || wants(p.gear(Gear::OffHand)))
        })
    }

    fn owner(&self) -> Option<i32> {
        let o = mob::of(self.e)?.owner?;
        self.w.entities.players.iter().copied().find(|p| self.w.entities.get(*p).is_some_and(|p| p.uuid == o && !p.is_dead()))
    }

    /// Goes to an owner on another island.
    fn call_owner(&mut self) {
        let Some(o) = mob::of(self.e).and_then(|m| m.owner) else { return };
        let Some(owner) = self.w.is_abroad(|_, u| u == o) else { return };
        let me = self.e.id;
        self.w.errand(move |w| {
            if w.entities.get(owner).is_some_and(|o| !o.is_dead() && !o.is_spectator()) {
                w.with_entity(me, |w, e| catch_up(e, w, owner));
            }
        });
    }

    /// Whether somebody looks an enderman in the eye, or a plugin says so.
    fn stared_at(&mut self, id: i32) -> bool {
        let yes = self.meets_eyes(id);
        if !rare::on(Rare::Stares) || self.w.entities.player(id).is_none() {
            return yes;
        }
        let ev = vs_plugin::kit::Event { by: rare::who(self.w, Some(id)), number: yes as i32 as f64, ..rare::about(self.e) };
        self.w.rare(Some(&mut *self.e), Rare::Stares, ev).is_some_and(|ev| ev.number != 0.0)
    }

    fn meets_eyes(&self, id: i32) -> bool {
        let Some(p) = self.w.entities.get(id) else { return false };
        if p.gear(Gear::Head).is(item::CARVED_PUMPKIN) {
            return false;
        }
        let d = sub(self.e.eyes(), p.eyes());
        let far = len(d);
        crate::geo::dot(super::look_vector(p.head, p.pitch), unit(d)) > 1.0 - 0.025 / far && crate::combat::sees(self.w, p, self.e)
    }

    /// `Goal.canUse`.
    fn wants(&mut self, g: &Goal, m: &mut Memo) -> bool {
        if !self.habit_allows(g) {
            return false;
        }
        match g {
            Goal::Own(o) => self.own_wants(*o, m),
            Goal::Wild(o) => self.wild_wants(*o, m),
            Goal::Warden | Goal::Breeze | Goal::Horde => true,
            Goal::More(a) => self.more_wants(*a, m),
            Goal::Habit(h) => self.habit_wants(*h, m),
            Goal::Float => {
                let e = &*self.e;
                let shallow = if e.kind == entity::FOX { 0.25 } else if e.eye < 0.4 { 0.0 } else { 0.4 };
                e.water.height > shallow || e.in_lava()
            }
            Goal::LookAt { who, far, chance } => {
                if self.e.rng.next_float() >= *chance {
                    return false;
                }
                if let Some(p) = self.blamed() {
                    m.who = Some(p);
                    return true;
                }
                let (e, w, c) = (&*self.e, &*self.w, &mut *self.c);
                m.who = nearest(w, e, who, [*far, 3.0, *far], |p| !p.is_spectator() && dist2(p.pos, e.pos) <= (far * visible(p, e.kind)).max(2.0).powi(2) && c.sees(w, e, p.id));
                m.who.is_some()
            }
            Goal::LookAround if wild::has_habits(self.e.kind) => self.chance(half(200)),
            Goal::LookAround => self.e.rng.next_float() < 0.02,
            Goal::Stroll { every, dry, idle, .. } => {
                if self.driven() || *idle && self.e.m().idle >= 100 || !more::may_wander(self.e) || !self.chance(half(*every)) {
                    return false;
                }
                self.stroll_to(*dry).is_some_and(|p| {
                    m.at = p;
                    true
                })
            }
            // Those with a brain set out again at once.
            Goal::Swim { every: 0, .. } => {
                let at = if self.e.in_water() { self.farther_water() } else { None };
                m.a = half(150 + self.e.rng.next_int_bounded(101));
                at.map(|p| m.at = p).is_some()
            }
            Goal::Swim { every, .. } => {
                if self.e.m().idle >= 100 || !more::may_wander(self.e) || !self.chance(half(*every)) {
                    return false;
                }
                swimmable(self.e, self.w, 10, 7).map(|p| m.at = p).is_some()
            }
            Goal::Fly { .. } => {
                let busy = if self.e.kind == entity::BEE { !self.c.idle() || !self.chance(10) } else { self.driven() || self.e.m().idle >= 100 || !self.chance(half(120)) };
                !busy && self.fly_spot().is_some_and(|p| {
                    m.at = p;
                    true
                })
            }
            Goal::Panic { .. } => {
                let recent = self.e.living.as_ref().and_then(|l| l.last_harm).is_some_and(|(kind, at)| {
                    self.e.ticks - at <= 40 && data().damage_tag(vs_data::ids::DamageTag::PanicCauses, kind)
                });
                if !recent {
                    return false;
                }
                if self.e.fire > 0 {
                    let p = self.e.block();
                    let near = crate::feature::cube(p, 5, 1).filter(|q| self.w.get(*q).is_water());
                    if let Some(q) = near.min_by_key(|q| (q.x - p.x).abs() + (q.y - p.y).abs() + (q.z - p.z).abs()) {
                        m.at = q.corner();
                        return true;
                    }
                }
                somewhere(self.e, self.w, 5, 4, false, None).is_some_and(|p| {
                    m.at = p;
                    true
                })
            }
            Goal::Breed { .. } => {
                if self.e.m().love <= 0 {
                    return false;
                }
                let e = &*self.e;
                m.who = nearest(self.w, e, &Who::Kinds(mates(e.kind)), [8.0; 3], |o| mob::of(o).is_some_and(|m| m.love > 0) && mob::matches_up(e, o));
                m.who.is_some() && self.agrees()
            }
            Goal::Tempt { .. } | Goal::CubeTempt => {
                if m.a > 0 {
                    m.a -= 1;
                    return false;
                }
                m.who = self.tempter();
                m.who.is_some()
            }
            Goal::FollowParent { .. } => {
                if self.e.m().age >= 0 {
                    return false;
                }
                let e = &*self.e;
                if wild::has_habits(e.kind) {
                    if !self.c.idle() {
                        return false;
                    }
                    m.who = nearest(self.w, e, &Who::Kinds(vec![e.kind]), [16.0; 3], |o| mob::of(o).is_some_and(|m| m.age >= 0));
                    return m.who.is_some_and(|p| (25.0..289.0).contains(&self.far(p)));
                }
                m.who = nearest(self.w, e, &Who::Kinds(vec![e.kind]), [8.0, 4.0, 8.0], |o| mob::of(o).is_some_and(|m| m.age >= 0));
                m.who.is_some_and(|p| self.far(p) >= 9.0)
            }
            Goal::Melee { .. } => {
                if self.archer() {
                    return false;
                }
                let now = self.w.env.game_time as i32;
                if now - m.c < 20 || self.e.kind == entity::SPIDER && !self.e.riders.is_empty() {
                    return false;
                }
                m.c = now;
                let Some(t) = self.target() else { return false };
                let to = self.w.entities.get(t).map(Entity::block).unwrap_or_default();
                let p = self.c.plan(self.e, self.w, to, 0);
                let ok = p.is_some() || in_reach(self.w, self.e, t);
                self.c.nav.path = p;
                ok
            }
            Goal::Pounce | Goal::CubeAttack => {
                m.who = self.target();
                m.who.is_some()
            }
            Goal::Leap { .. } => {
                let Some(t) = self.target() else { return false };
                let d = self.far(t);
                self.e.riders.is_empty() && (4.0..=16.0).contains(&d) && self.e.on_ground && self.chance(half(5))
            }
            Goal::Avoid { who, far, .. } => {
                let (e, w) = (&*self.e, &*self.w);
                let tame = mob::of(e).is_some_and(|m| m.is(bit::TAME));
                if tame && matches!(who, Who::Player) {
                    return false;
                }
                let c = &mut *self.c;
                m.who = nearest(w, e, who, [*far, 3.0, *far], |o| {
                    let shy = o.player().is_none_or(|p| !p.mode.invulnerable()) && dist2(o.pos, e.pos) <= far * far;
                    shy && !habits::at_ease(e, o) && c.sees(w, e, o.id)
                });
                let Some(t) = m.who.and_then(|i| self.w.entities.get(i)).map(|t| t.pos) else { return false };
                let Some(to) = somewhere(self.e, self.w, 16, 7, false, Some(sub(self.e.pos, t))) else { return false };
                if dist2(t, to) < dist2(t, self.e.pos) {
                    return false;
                }
                let p = self.c.plan(self.e, self.w, block_at(to), 0);
                let ok = p.is_some();
                self.c.nav.path = p;
                ok
            }
            Goal::BuckOff { .. } => {
                let ridden_by_mob = |e: &Entity| e.kind == entity::ZOMBIE_HORSE && e.riders.first().and_then(|r| self.w.entities.get(*r)).is_some_and(|r| mob::of(r).is_some());
                if self.e.has_bit(bit::TAME) || self.e.riders.is_empty() || ridden_by_mob(self.e) {
                    return false;
                }
                somewhere(self.e, self.w, 5, 4, false, None).is_some_and(|p| {
                    m.at = p;
                    true
                })
            }
            Goal::ShunSun => self.w.env.sky_darken() < 4 && self.e.gear(Gear::Head).is_empty(),
            Goal::FleeSun { .. } => {
                if self.e.m().target.is_some() || self.w.env.sky_darken() >= 4 || self.e.fire <= 0 || !self.w.sees_sky(self.e.block()) || !self.e.gear(Gear::Head).is_empty() {
                    return false;
                }
                self.shade().is_some_and(|p| {
                    m.at = p;
                    true
                })
            }
            Goal::Graze => {
                let n = if self.e.is_baby() { 50 } else { 1000 };
                if !self.chance(half(n)) {
                    return false;
                }
                let p = self.e.block();
                self.w.get(p).tag(T::EdibleForSheep) || self.w.get(p.rel(Dir::Down)).is(block::GRASS_BLOCK)
            }
            Goal::Swell => {
                let near = self.target().is_some_and(|t| self.far(t) < 9.0);
                self.e.m().swell_dir > 0 || near
            }
            Goal::CubeFloat => self.e.in_water() || self.e.in_lava(),
            Goal::CubeSeek => {
                let cube = self.e.m();
                if cube.age < 0 || cube.clock > 0 {
                    return false;
                }
                let at = self.e.pos;
                let near = self.w.entities.find(&inflate(self.e.aabb(), [8.0; 3]), sulfur::lies);
                let far = |i: &i32| self.w.entities.get(*i).map_or(f64::MAX, |o| dist2(o.pos, at));
                m.who = near.into_iter().min_by(|a, b| far(a).total_cmp(&far(b)));
                m.who.is_some()
            }
            Goal::CubeTurn => self.target().is_none() && (self.e.on_ground || self.e.in_water() || self.e.in_lava()),
            Goal::CubeHop => self.e.vehicle.is_none(),
            Goal::Drift | Goal::Live => true,
            Goal::SquidFlee => {
                m.who = self.e.living.as_ref().and_then(|l| l.attacker);
                self.e.in_water() && m.who.is_some_and(|a| self.far(a) < 100.0)
            }
            Goal::Bow { .. } => self.target().is_some() && self.holds(item::BOW),
            Goal::Gather => wither::asleep(self.e),
            Goal::Peek => self.peeks(),
            Goal::Besiege => self.w.env.difficulty > 0 && self.target().is_some_and(|t| self.w.entities.get(t).is_some_and(|t| !t.is_dead())),
            Goal::ToLava => self.wants_lava(m),
            Goal::Spear => self.target().is_some() && nether::holds_spear(self.e.gear(Gear::Hand)),
            Goal::Crossbow { .. } => self.target().is_some() && self.holds(item::CROSSBOW),
            Goal::Throw { .. } => {
                m.who = self.target();
                m.who.is_some() && (self.e.kind != entity::DROWNED || self.holds(item::TRIDENT)) && (self.e.kind != entity::FROSTBITE || self.keeps_apart(25.0))
            }
            Goal::FollowOwner { start, .. } => {
                m.who = self.owner();
                let free = !self.e.m().sitting && self.e.vehicle.is_none() && self.e.leash().is_none();
                if free && m.who.is_none() && self.w.many && self.e.ticks % 10 < 2 {
                    self.call_owner();
                }
                free && m.who.is_some_and(|o| self.far(o) >= start * start && !self.w.entities.get(o).is_some_and(Entity::is_spectator))
            }
            Goal::Sit => {
                let sits = self.e.m().sitting;
                if !sits && !self.e.has_bit(bit::TAME) || self.e.in_water() || !self.e.on_ground {
                    return false;
                }
                let threatened = self.owner().and_then(|o| self.w.entities.get(o)).is_some_and(|o| {
                    dist2(o.pos, self.e.pos) < 144.0 && o.living.as_ref().is_some_and(|l| l.attacker.is_some())
                });
                let abroad = |t: &Self| mob::of(t.e).and_then(|m| m.owner).is_some_and(|o| t.w.is_abroad(|_, u| u == o).is_some());
                self.owner().is_none() && !abroad(self) || !threatened && sits
            }
            Goal::Approach { within, .. } => {
                m.who = self.target();
                let Some(t) = m.who.filter(|t| self.far(*t) <= within * within) else { return false };
                let to = self.w.entities.get(t).map_or([0.0; 3], |t| t.pos);
                somewhere(self.e, self.w, 16, 7, false, Some(sub(to, self.e.pos))).is_some_and(|p| {
                    m.at = p;
                    true
                })
            }
            Goal::Fireballs | Goal::GhastShoot => {
                m.who = self.target();
                m.who.is_some()
            }
            Goal::GhastLook => true,
            Goal::GhastWander => {
                if self.c.step != Step::Go {
                    return true;
                }
                let d = dist2(self.c.want, self.e.pos);
                !(1.0..=3600.0).contains(&d)
            }
            Goal::Beam => {
                m.who = self.target();
                m.who.is_some()
            }
            Goal::TakeBlock => self.e.m().carries.is_none() && self.w.griefing(self.e.block()) && self.chance(half(20)),
            Goal::LeaveBlock => self.e.m().carries.is_some() && self.w.griefing(self.e.block()) && self.chance(half(2000)),
            Goal::Stare => {
                m.who = self.target().filter(|t| self.w.entities.get(*t).is_some_and(|t| t.player().is_some()));
                m.who.is_some_and(|t| self.far(t) <= 256.0 && self.stared_at(t))
            }
            Goal::HateAll { .. } => {
                if !self.w.env.rules.universal_anger {
                    return false;
                }
                let Some((id, at)) = self.e.living.as_ref().and_then(|l| l.attacker.map(|a| (a, l.attacked_at))) else { return false };
                let hit = at > m.a && self.w.entities.get(id).is_some_and(|o| o.player().is_some());
                if hit {
                    m.a = at;
                }
                hit
            }
            Goal::Revenge { spares, .. } => {
                let Some((id, at)) = self.e.living.as_ref().and_then(|l| l.attacker.map(|a| (a, l.attacked_at))) else { return false };
                if at == m.a || !good_target(self.c, self.w, self.e, id, f64::from(range(self.e) as f32), false) {
                    return false;
                }
                let by = self.w.entities.get(id).filter(|b| within_bound(self.e, b.block()));
                if by.is_none() || *spares && by.is_some_and(|b| crate::raid::is_raider(b.kind)) || self.w.env.rules.universal_anger && by.is_some_and(|b| b.player().is_some()) {
                    return false;
                }
                m.who = Some(id);
                m.b = at;
                true
            }
            Goal::Nearest { who, every, only_if, .. } => {
                if *every > 0 && self.e.rng.next_int_bounded(*every) != 0 {
                    return false;
                }
                match only_if {
                    Only::Dark if brightness(self.w, self.e.block()) >= 0.5 => return false,
                    Only::Wild if self.e.has_bit(bit::TAME) => return false,
                    Only::Red | Only::Hatchlings if self.e.kind == entity::FOX && self.e.m().look != 0 => return false,
                    Only::White | Only::WhiteHatchlings if self.e.m().look == 0 => return false,
                    Only::Johnny => {
                        let named = self.e.name.as_ref().is_some_and(|n| n.as_str() == Some("Johnny") || n.as_compound().and_then(|c| c.str("text")) == Some("Johnny"));
                        let Some(b) = crate::raid::band_mut(self.e) else { return false };
                        b.johnny |= named;
                        if !b.johnny {
                            return false;
                        }
                    }
                    Only::Always if self.e.kind == entity::WITCH && crate::raid::band(self.e).is_some_and(|b| b.heals_at > self.w.env.game_time) => return false,
                    Only::Allies if self.w.team_of(self.e).is_none() => return false,
                    Only::Adult | Only::Cubs if self.e.is_baby() => return false,
                    Only::Hated if self.e.m().anger <= self.w.env.game_time => return false,
                    _ => {}
                }
                let far = range(self.e);
                let (e, w, c) = (&*self.e, &*self.w, &mut *self.c);
                m.who = nearest(w, e, who, [far; 3], |t| {
                    let fits = match only_if {
                        Only::Hated => hates(e, w, t),
                        Only::Hatchlings | Only::WhiteHatchlings => t.is_baby() && !t.in_water(),
                        Only::Level => (t.pos[1] - e.pos[1]).abs() <= 4.0,
                        Only::Grown => !t.is_baby(),
                        Only::Allies => is_enemy(t) && shulker::in_view(e, t, far),
                        Only::InView => w.env.difficulty > 0 && shulker::in_view(e, t, far),
                        Only::Apart => crate::geo::dist2(t.pos, e.pos) > 9.0,
                        Only::Cubs => dist2(t.pos, e.pos) < range(e) * range(e) / 4.0 && w.entities.any(&inflate(e.aabb(), [8.0, 4.0, 8.0]), |o| o.kind == entity::POLAR_BEAR && o.is_baby()),
                        Only::Strays => !t.has_bit(bit::TAME) && dist2(t.pos, e.pos) <= (range(e) * 0.25).powi(2),
                        Only::Always if e.kind == entity::DROWNED && t.player().is_some() => habits::within_reach(t, w),
                        Only::Monsters => is_enemy(t) && t.kind != entity::CREEPER,
                        _ => true,
                    };
                    // Whoever it goes for has to be in sight at first. `see` only tells whether it stays that way.
                    fits && good_target(c, w, e, t.id, far, true)
                });
                m.who.is_some()
            }
            Goal::Protect | Goal::Assist => {
                if !self.e.has_bit(bit::TAME) || self.e.m().sitting {
                    return false;
                }
                let Some(o) = self.owner().and_then(|o| self.w.entities.get(o)) else { return false };
                let Some(l) = &o.living else { return false };
                let (id, at) = if matches!(g, Goal::Protect) { (l.attacker, l.attacked_at) } else { (l.last_target, l.last_target_at) };
                let Some(id) = id.filter(|_| at != m.a) else { return false };
                let peaceful = self.w.entities.get(id).is_some_and(|t| matches!(t.kind, entity::CREEPER | entity::GHAST | entity::ARMOR_STAND));
                // Wolves do not fight other players for owners who could not hurt them.
                let kept = self.e.kind == entity::WOLF && self.w.entities.get(id).is_some_and(|t| t.player().is_some() && o.player().is_some() && (!self.w.env.rules.pvp || self.w.spares(o, t)));
                if peaceful || kept || !good_target(self.c, self.w, self.e, id, f64::MAX, true) {
                    return false;
                }
                (m.who, m.b) = (Some(id), at);
                true
            }
            Goal::StaredAt => {
                let far = range(self.e);
                let near: Vec<i32> = self.w.entities.players.clone();
                m.who = near.into_iter().find(|p| {
                    good_target(self.c, self.w, self.e, *p, far, true)
                        && (self.stared_at(*p) || self.w.entities.get(*p).is_some_and(|t| hates(self.e, self.w, t)))
                });
                m.who.is_some()
            }
        }
    }

    /// Skeletons fight with their hands only as long as they have no bow.
    fn archer(&self) -> bool {
        use entity::*;
        matches!(self.e.kind, SKELETON | STRAY | BOGGED | PARCHED | WITHER_SKELETON) && self.holds(item::BOW)
    }

    fn holds(&self, i: u16) -> bool {
        self.e.gear(Gear::Hand).is(i) || self.e.gear(Gear::OffHand).is(i)
    }

    /// `Goal.canContinueToUse`.
    fn goes_on(&mut self, g: &Goal, m: &mut Memo) -> bool {
        if self.habit_ends(g) {
            return false;
        }
        match g {
            Goal::LookAt { far, .. } => m.a > 0 && alive(self.w, m.who).is_some() && m.who.is_some_and(|t| self.far(t) <= far * far),
            Goal::LookAround => m.a >= 0,
            Goal::Stroll { .. } | Goal::Swim { .. } | Goal::Fly { .. } => !self.c.idle() && !self.driven(),
            Goal::Panic { .. } | Goal::Avoid { .. } | Goal::FleeSun { .. } => !self.c.idle(),
            Goal::Breed { .. } => {
                m.a < 60 && self.e.m().love > 0 && alive(self.w, m.who).and_then(mob::of).is_some_and(|o| o.love > 0)
            }
            Goal::FollowParent { .. } if wild::has_habits(self.e.kind) => {
                self.e.m().age < 0 && alive(self.w, m.who).is_some() && !self.c.idle() && m.who.is_some_and(|p| self.steps_to(p) > 4)
            }
            Goal::FollowParent { .. } => {
                self.e.m().age < 0 && alive(self.w, m.who).is_some() && m.who.is_some_and(|p| (9.0..=256.0).contains(&self.far(p)))
            }
            Goal::Melee { chase, .. } => {
                if self.archer() {
                    return false;
                }
                if matches!(self.e.kind, entity::SPIDER | entity::CAVE_SPIDER) && brightness(self.w, self.e.block()) >= 0.5 && self.e.rng.next_int_bounded(100) == 0 {
                    self.e.m().target = None;
                    return false;
                }
                let Some(t) = self.target() else { return false };
                if !chase { !self.c.idle() } else { self.w.entities.get(t).is_some_and(|t| within_bound(self.e, t.block()) && t.player().is_none_or(|p| !p.mode.invulnerable())) }
            }
            Goal::Pounce => {
                let live = alive(self.w, m.who).is_some() && m.who.is_some_and(|t| self.far(t) <= 225.0);
                live && (!self.c.idle() || self.wants(g, m))
            }
            Goal::Leap { .. } => !self.e.on_ground,
            Goal::BuckOff { .. } => !self.e.has_bit(bit::TAME) && !self.c.idle() && !self.e.riders.is_empty(),
            Goal::Graze => m.a > 0,
            Goal::CubeAttack => {
                m.a -= 1;
                self.target().is_some() && m.a > 0
            }
            Goal::Throw { .. } if self.e.kind == entity::FROSTBITE => {
                m.who = self.target().or(m.who);
                self.keeps_apart(9.0)
            }
            Goal::Throw { .. } => self.wants(g, m) || alive(self.w, m.who).is_some() && !self.c.idle(),
            Goal::Gather => wither::asleep(self.e),
            Goal::Peek => self.target().is_none() && m.a > 0,
            Goal::ToLava => self.still_wants_lava(m),
            Goal::Spear => self.wants(g, m),
            Goal::Bow { .. } => (self.wants(g, m) || !self.c.idle()) && self.holds(item::BOW),
            Goal::FollowOwner { stop, .. } => !self.c.idle() && !self.e.m().sitting && m.who.is_some_and(|o| self.far(o) > stop * stop),
            Goal::Sit => self.e.m().sitting,
            Goal::Approach { within, .. } => !self.c.idle() && alive(self.w, m.who).is_some() && m.who.is_some_and(|t| self.far(t) < within * within),
            Goal::GhastWander | Goal::TakeBlock | Goal::LeaveBlock => false,
            Goal::Beam => m.who == self.target() && (self.e.kind == entity::ELDER_GUARDIAN || m.who.is_some_and(|t| self.far(t) > 9.0)),
            Goal::Revenge { .. } | Goal::Nearest { .. } | Goal::Protect | Goal::Assist => self.keeps_target(g, m),
            Goal::StaredAt => {
                if m.b == 0 {
                    let Some(t) = m.who else { return false };
                    if !self.stared_at(t) && !self.w.entities.get(t).is_some_and(|t| hates(self.e, self.w, t)) {
                        return false;
                    }
                    let at = self.eyes_of(t);
                    face(self.e, at, 10.0, 10.0);
                    true
                } else {
                    m.who.is_some_and(|t| self.w.entities.get(t).is_some_and(|t| may_attack(self.w, self.e, t)))
                }
            }
            Goal::Own(o) => self.own_goes_on(*o, m),
            Goal::Wild(o) => self.wild_goes_on(*o, m),
            Goal::Warden | Goal::Breeze | Goal::Horde => true,
            Goal::More(a) => self.more_goes_on(*a, m),
            Goal::Habit(h) => self.habit_goes_on(*h, m),
            _ => self.wants(g, m),
        }
    }

    /// `TargetGoal.canContinueToUse`.
    fn keeps_target(&mut self, g: &Goal, m: &mut Memo) -> bool {
        let Some(id) = self.e.m().target.or(m.who) else { return false };
        let Some(t) = self.w.entities.get(id) else { return false };
        let far = range(self.e);
        if !may_attack(self.w, self.e, t) || dist2(t.pos, self.e.pos) > far * far {
            return false;
        }
        let (see, memory) = match g {
            Goal::Nearest { see, .. } => (*see, 60),
            Goal::Revenge { .. } => (true, 300),
            _ => (false, 60),
        };
        if see {
            if self.c.sees(self.w, self.e, id) {
                m.c = 0;
            } else {
                m.c += 1;
                if m.c > half(memory) {
                    return false;
                }
            }
        }
        set_target(self.e, self.w, Some(id));
        true
    }

    fn begin(&mut self, g: &Goal, m: &mut Memo) {
        match g {
            Goal::Own(o) => self.own_begin(*o, m),
            Goal::Peek => {
                m.a = half(20 * (1 + self.e.rng.next_int_bounded(3)));
                self.opens(30);
            }
            Goal::Besiege => {
                m.a = 20;
                self.opens(100);
            }
            Goal::ToLava => {
                m.a = 0;
                self.set_out(block_at(m.at), 1, 1.0);
            }
            Goal::Wild(o) => self.wild_begin(*o, m),
            Goal::More(a) => self.more_begin(*a, m),
            Goal::Habit(h) => self.habit_begin(*h, m),
            Goal::LookAt { .. } => {
                m.a = half(40 + self.e.rng.next_int_bounded(40));
                if let Some(x) = &mut self.e.m().wild {
                    x.gaze = m.who;
                }
            }
            Goal::HateAll { others } => grudge::hate_all(self.e, self.w, *others),
            Goal::LookAround => {
                let a = std::f64::consts::TAU * self.e.rng.next_double();
                m.at = [a.cos(), 0.0, a.sin()];
                m.a = 20 + self.e.rng.next_int_bounded(20);
            }
            Goal::Stroll { speed, .. }
            | Goal::Swim { speed, .. }
            | Goal::Fly { speed }
            | Goal::Panic { speed }
            | Goal::FleeSun { speed }
            | Goal::BuckOff { speed }
            | Goal::Approach { speed, .. } => {
                self.c.to(self.e, self.w, m.at, *speed);
            }
            Goal::Avoid { walk, .. } => {
                let p = self.c.nav.path.take();
                self.c.follow(self.e, self.w, p, *walk);
            }
            Goal::Melee { speed, .. } => {
                let p = self.c.nav.path.take();
                self.c.follow(self.e, self.w, p, *speed);
                self.e.m().mark(bit::ANGRY, true);
                (m.path, m.a, m.at) = (0, 0, [0.0; 3]);
            }
            Goal::Bow { .. } => {
                self.e.m().mark(bit::ANGRY, true);
                (m.a, m.b, m.c) = (-1, 0, -1);
            }
            Goal::Throw { .. } => {
                (m.a, m.b) = (-1, 0);
                if self.e.kind == entity::FROSTBITE {
                    self.e.m().mark(bit::ANGRY, true);
                }
            }
            Goal::Crossbow { .. } => (m.a, m.b, m.c) = (0, 0, 0),
            Goal::Leap { up } => {
                let Some(t) = self.target().and_then(|t| self.w.entities.get(t)).map(|t| t.pos) else { return };
                let mut d = sub(t, self.e.pos);
                d[1] = 0.0;
                if crate::geo::len2(d) > 1e-7 {
                    d = add(scale(unit(d), 0.4), scale(self.e.vel, 0.2));
                }
                self.e.vel = [d[0], *up, d[2]];
            }
            Goal::ShunSun => self.c.shade = true,
            Goal::Graze => {
                m.a = half(40);
                self.e.event(self.w, 10);
                self.c.halt();
            }
            Goal::Swell | Goal::Stare | Goal::Sit => {
                self.c.halt();
                if matches!(g, Goal::Sit) {
                    self.e.m().target = None;
                }
            }
            Goal::CubeAttack => m.a = half(300),
            Goal::Breed { .. } | Goal::FollowParent { .. } | Goal::FollowOwner { .. } => (m.a, m.path) = (0, 0),
            Goal::Fireballs => (m.a, m.b) = (0, 0),
            Goal::GhastShoot => m.a = 0,
            Goal::GhastWander => {
                let mut r = || ((self.e.rng.next_float() * 2.0 - 1.0) * 16.0) as f64;
                let by = [r(), r(), r()];
                self.c.go(add(self.e.pos, by), 1.0);
            }
            Goal::Beam => {
                m.a = -10;
                self.c.halt();
            }
            Goal::Revenge { calls, .. } => {
                m.a = m.b;
                m.c = 0;
                set_target(self.e, self.w, m.who);
                if *calls {
                    self.call_others(m.who);
                }
            }
            Goal::Protect | Goal::Assist => {
                m.a = m.b;
                set_target(self.e, self.w, m.who);
            }
            Goal::Nearest { .. } => {
                m.c = 0;
                set_target(self.e, self.w, m.who);
            }
            Goal::StaredAt => {
                (m.a, m.b, m.c) = (half(5), 0, 0);
                self.e.m().mark(bit::STARED_AT, true);
            }
            _ => {}
        }
    }

    /// `alertOthers`.
    fn call_others(&mut self, at: Option<i32>) {
        let far = range(self.e);
        let (kind, me) = (self.e.kind, self.e.id);
        let b = inflate(self.e.aabb(), [far, 10.0, far]);
        let friends = self.w.entities.find(&b, |o| o.kind == kind && o.id != me && Some(o.id) != at && mob::of(o).is_some_and(|m| m.target.is_none()));
        for f in friends {
            self.w.with_entity(f, |w, o| {
                if !o.has_bit(bit::TAME) && !at.and_then(|t| w.entities.get(t)).is_some_and(|t| w.allied(o, t)) && habits::joins_in(o) {
                    set_target(o, w, at);
                }
            });
        }
    }

    fn end(&mut self, g: &Goal, m: &mut Memo) {
        m.who = if matches!(g, Goal::Revenge { .. }) { m.who } else { None };
        match g {
            Goal::Own(o) => self.own_end(*o, m),
            Goal::LookAt { .. } => {
                if let Some(x) = &mut self.e.m().wild {
                    x.gaze = None;
                }
            }
            Goal::Peek if self.target().is_some() => {}
            Goal::Peek | Goal::Besiege => self.opens(0),
            Goal::Wild(o) => self.wild_end(*o, m),
            Goal::More(a) => self.more_end(*a, m),
            Goal::Habit(h) => self.habit_end(*h, m),
            Goal::Stroll { .. } | Goal::Swim { .. } | Goal::FollowOwner { .. } | Goal::Pounce => self.c.halt(),
            Goal::Tempt { .. } | Goal::CubeTempt => {
                self.c.halt();
                m.a = half(100);
            }
            Goal::Melee { .. } => {
                let bad = self.e.m().target.and_then(|t| self.w.entities.get(t)).is_none_or(|t| t.player().is_some_and(|p| p.mode.invulnerable()));
                if bad {
                    self.e.m().target = None;
                }
                self.e.m().mark(bit::ANGRY, false);
                if self.e.kind == entity::POLAR_BEAR {
                    self.e.m().mark(bit::REARING, false);
                }
                self.c.halt();
            }
            Goal::Bow { .. } | Goal::Crossbow { .. } | Goal::Spear => {
                self.e.m().mark(bit::ANGRY | bit::BUSY, false);
                if let Some(l) = &mut self.e.living {
                    l.using = None;
                }
            }
            Goal::Throw { .. } if self.e.kind == entity::FROSTBITE => self.e.m().mark(bit::ANGRY, false),
            Goal::ShunSun => self.c.shade = false,
            Goal::Graze => m.a = 0,
            Goal::Swell => self.e.m().swell_dir = -1,
            Goal::Fireballs | Goal::GhastShoot => self.e.m().mark(bit::BUSY, false),
            Goal::Beam => {
                self.e.m().mark(bit::BUSY, false);
                self.e.m().target = None;
            }
            Goal::Revenge { .. } | Goal::Nearest { .. } | Goal::Protect | Goal::Assist => self.e.m().target = None,
            Goal::StaredAt => {
                self.e.m().target = None;
                self.e.m().mark(bit::STARED_AT, false);
            }
            _ => {}
        }
    }

    fn work(&mut self, g: &Goal, m: &mut Memo) {
        match g {
            // Tadpoles have the brain of an animal and the goals of a fish, and those are faster.
            Goal::Swim { every: 0, .. } if self.e.kind == entity::TADPOLE => {
                if self.c.nav.speed < 1.0 && self.chance(half(40)) && let Some(p) = swimmable(self.e, self.w, 10, 7) {
                    self.c.to(self.e, self.w, p, 1.0);
                }
            }
            Goal::Swim { every: 0, .. } => {
                m.a -= 1;
                if m.a <= 0 {
                    self.c.halt();
                }
            }
            Goal::Live => self.live(),
            Goal::Own(o) => self.own_work(*o, m),
            Goal::Wild(o) => self.wild_work(*o, m),
            Goal::Warden => self.warden(),
            Goal::Horde => self.horde(),
            Goal::Spear => self.lance(m),
            Goal::Peek => m.a -= 1,
            Goal::Besiege => self.fire_at_will(m),
            Goal::ToLava => self.to_lava(m),
            Goal::Breeze => self.breeze(),
            Goal::More(a) => self.more_work(*a, m),
            Goal::Habit(h) => self.habit_work(*h, m),
            Goal::Panic { speed } if self.e.kind == entity::RABBIT => self.c.hop_at(self.e, *speed),
            Goal::Float | Goal::CubeFloat => {
                if self.e.rng.next_float() < 0.8 {
                    self.c.jump = true;
                }
                if matches!(g, Goal::CubeFloat) {
                    self.c.step = Step::Go;
                    self.c.speed = 1.2;
                }
            }
            Goal::LookAt { .. } => {
                if let Some(t) = m.who {
                    let at = self.eyes_of(t);
                    self.c.look_at(self.e, at);
                }
                m.a -= 1;
            }
            Goal::LookAround => {
                m.a -= 1;
                let at = add(self.e.eyes(), m.at);
                self.c.look_at(self.e, at);
            }
            Goal::Breed { speed } => {
                let Some(o) = m.who else { return };
                let tilt = self.tilt();
                self.watch(o, 10.0, tilt);
                self.c.to_entity(self.e, self.w, o, 1, *speed);
                m.a += 1;
                if m.a >= half(60) && self.far(o) < 9.0 {
                    mob::breed(self.e, self.w, o);
                    m.a = 60;
                }
            }
            Goal::Tempt { speed, stop } => {
                let Some(p) = m.who else { return };
                let (neck, tilt) = (neck(self.e) + 20.0, self.tilt());
                self.watch(p, neck, tilt);
                let young = self.e.is_baby() && matches!(self.e.kind, entity::CAMEL | entity::SNIFFER | entity::ARMADILLO | entity::NAUTILUS | entity::ZOMBIE_NAUTILUS);
                let stop = stop - young as i32 as f64;
                if self.far(p) < stop * stop { self.c.halt() } else { _ = self.c.to_entity(self.e, self.w, p, 1, *speed) }
            }
            Goal::FollowParent { speed } => {
                m.path -= 1;
                if m.path <= 0 {
                    m.path = half(10);
                    if let Some(p) = m.who {
                        self.c.to_entity(self.e, self.w, p, 1, *speed);
                    }
                }
            }
            Goal::Melee { speed, chase } => self.fight(m, *speed, *chase),
            Goal::Pounce => {
                let Some(t) = m.who else { return };
                self.watch(t, 30.0, 30.0);
                let near = (self.e.width as f64 * 2.0).powi(2);
                let d = self.far(t);
                let speed = if d > near && d < 16.0 { 1.33 } else if d < 225.0 { 0.6 } else { 0.8 };
                self.c.to_entity(self.e, self.w, t, 1, speed);
                m.a = (m.a - 1).max(0);
                if d <= near && m.a <= 0 {
                    m.a = 20;
                    strike(self.e, self.w, t);
                }
            }
            Goal::Avoid { walk, run, .. } => {
                let near = m.who.is_some_and(|t| self.far(t) < 49.0);
                self.c.nav.speed = if near { *run } else { *walk };
            }
            Goal::BuckOff { .. } => {
                if !self.chance(half(50)) {
                    return;
                }
                let Some(r) = self.e.riders.first().copied() else { return };
                let most = if matches!(self.e.kind, entity::LLAMA | entity::TRADER_LLAMA) { 30 } else { 100 };
                let most = self.e.whim.as_ref().and_then(|w| w.temper).unwrap_or(most).max(1);
                if let Some(u) = self.w.entities.get(r).filter(|r| r.player().is_some()).map(|r| r.uuid) {
                    if self.e.rng.next_int_bounded(most) < self.e.m().temper {
                        let x = self.e.m();
                        x.owner = Some(u);
                        x.mark(bit::TAME | bit::STAYS, true);
                        self.w.feat(r, Feat::Tamed(Snap::of(self.e)));
                        self.e.event(self.w, 7);
                        return;
                    }
                    let x = self.e.m();
                    x.temper = (x.temper + 5).min(most);
                }
                self.w.eject(self.e);
                self.e.voice(self.w, Voice::Hurt);
                self.e.event(self.w, 6);
            }
            Goal::Graze => {
                m.a = (m.a - 1).max(0);
                if m.a == half(4) {
                    self.graze();
                }
            }
            Goal::Swell => {
                let t = self.target();
                let near = t.is_some_and(|t| self.far(t) <= 49.0 && self.c.sees(self.w, self.e, t));
                self.e.m().swell_dir = if near { 1 } else { -1 };
            }
            Goal::CubeAttack => {
                if let Some(t) = self.target() {
                    let at = self.eyes_of(t);
                    face(self.e, at, 10.0, 10.0);
                }
                self.c.face = self.e.yaw;
                self.c.fierce = self.e.m().size > 1 || self.e.kind == entity::MAGMA_CUBE;
            }
            Goal::CubeTempt => {
                let Some(p) = m.who else { return };
                let (neck, tilt) = (neck(self.e) + 20.0, self.tilt());
                self.watch(p, neck, tilt);
                if self.far(p) < 1.0 {
                    // Close enough: it only stops hopping.
                    self.c.step = Step::Go;
                    self.c.speed = 0.0;
                    return;
                }
                let at = self.eyes_of(p);
                face(self.e, at, 10.0, 10.0);
                (self.c.face, self.c.fierce) = (self.e.yaw, true);
            }
            Goal::CubeSeek => {
                let Some(at) = m.who.and_then(|i| self.w.entities.get(i)).map(Entity::eyes) else { return };
                face(self.e, at, 10.0, 10.0);
                (self.c.face, self.c.fierce) = (self.e.yaw, true);
            }
            Goal::CubeTurn => {
                m.a -= 1;
                if m.a <= 0 {
                    m.a = half(40 + self.e.rng.next_int_bounded(60));
                    self.c.face = self.e.rng.next_int_bounded(360) as f32;
                }
                self.c.fierce = false;
            }
            Goal::CubeHop => {
                self.c.step = Step::Go;
                self.c.speed = 1.0;
            }
            Goal::Drift => {
                if self.e.m().idle > 100 {
                    self.c.drift = [0.0; 3];
                } else if self.chance(half(50)) || !self.e.was_in_water || self.c.drift == [0.0; 3] {
                    let a = (self.e.rng.next_float() * std::f32::consts::TAU) as f64;
                    let up = -0.1 + self.e.rng.next_float() * 0.2;
                    self.c.drift = [(mth::cos(a) * 0.2) as f64, up as f64, (mth::sin(a) * 0.2) as f64];
                }
            }
            Goal::SquidFlee => {
                let Some(from) = m.who.and_then(|a| self.w.entities.get(a)).map(|a| a.pos) else { return };
                let mut d = sub(self.e.pos, from);
                let s = self.w.get(block_at(add(self.e.pos, d)));
                if s.is_water() || s.is_air() {
                    let far = len(d);
                    let speed = if far > 5.0 { 3.0 - (far - 5.0) / 5.0 } else { 3.0 };
                    if far > 0.0 && speed > 0.0 {
                        d = scale(d, speed);
                    }
                    if s.is_air() {
                        d[1] = 0.0;
                    }
                    self.c.drift = scale(d, 0.05);
                }
            }
            Goal::Bow { speed, wait, far } => self.shoot_bow(m, *speed, *wait, *far),
            Goal::Throw { speed, low, high, far } => {
                let Some(t) = m.who else { return };
                let d = self.far(t);
                let sees = self.c.sees(self.w, self.e, t);
                m.b = if sees { m.b + 1 } else { 0 };
                let frosty = self.e.kind == entity::FROSTBITE;
                let (low, high) = match self.w.env.difficulty {
                    _ if !frosty => (*low, *high),
                    1 => (60, 60),
                    3 => (15, 30),
                    _ => (20, 40),
                };
                if d <= far * far && m.b >= 5 && !frosty { self.c.halt() } else { _ = self.c.to_entity(self.e, self.w, t, 1, *speed) }
                self.watch(t, 30.0, 30.0);
                m.a -= 1;
                let part = d.sqrt() / far;
                let next = |p: f64| (p * (high - low) as f64 + low as f64).floor() as i32;
                if m.a == 0 {
                    if sees {
                        throw_at(self.e, self.w, t, (part as f32).clamp(0.1, 1.0));
                        m.a = next(part);
                    }
                } else if m.a < 0 {
                    m.a = next(part);
                }
            }
            Goal::Crossbow { speed, far } => self.shoot_crossbow(m, *speed, *far),
            Goal::FollowOwner { speed, .. } => {
                let Some(o) = m.who else { return };
                let lost = self.far(o) >= 144.0;
                if !lost {
                    let tilt = self.tilt();
                    self.watch(o, 10.0, tilt);
                }
                m.path -= 1;
                if m.path <= 0 {
                    m.path = half(10);
                    if lost && self.w.entities.get(o).is_none() { self.call_owner() } else if lost { self.catch_up(o) } else { _ = self.c.to_entity(self.e, self.w, o, 1, *speed) }
                }
            }
            Goal::Fireballs => self.blaze(m),
            Goal::GhastLook => {
                let d = match self.target().filter(|t| self.far(*t) < 4096.0) {
                    Some(t) => sub(self.eyes_of(t), self.e.pos),
                    None => self.e.vel,
                };
                self.e.yaw = -(mth::atan2(d[0], d[2]) as f32).to_degrees();
                self.e.head = self.e.yaw;
                if let Some(l) = &mut self.e.living {
                    l.body_yaw = self.e.yaw;
                }
            }
            Goal::GhastShoot => {
                let Some(t) = m.who else { return };
                if self.far(t) < 4096.0 && self.c.sees(self.w, self.e, t) {
                    m.a += 1;
                    if m.a == 10 {
                        self.w.level_event(None, 1015, self.e.block(), 0);
                    }
                    if m.a == 20 {
                        let look = self.e.look();
                        let e = &*self.e;
                        let from = [e.pos[0] + look[0] * 4.0, e.pos[1] + e.height as f64 * 0.5 + 0.5, e.pos[2] + look[2] * 4.0];
                        let aim = self.w.entities.get(t).map_or([0.0; 3], |t| [t.pos[0], t.pos[1] + t.height as f64 * 0.5, t.pos[2]]);
                        self.w.level_event(None, 1016, self.e.block(), 0);
                        shot::fireball(self.w, entity::FIREBALL, from, sub(aim, from), Some(self.e.id), self.e.whim.as_ref().and_then(|w| w.power).unwrap_or(1) as f32);
                        m.a = -40;
                    }
                } else if m.a > 0 {
                    m.a -= 1;
                }
                self.e.m().mark(bit::BUSY, m.a > 10);
            }
            Goal::Beam => {
                let Some(t) = m.who else { return };
                self.c.halt();
                self.watch(t, 90.0, 90.0);
                if !self.c.sees(self.w, self.e, t) {
                    self.e.m().target = None;
                    return;
                }
                m.a += 1;
                let long = if self.e.kind == entity::ELDER_GUARDIAN { 60 } else { 80 };
                if m.a == 0 {
                    self.e.m().mark(bit::BUSY, true);
                    self.e.event(self.w, 21);
                } else if m.a >= long {
                    let n = 1.0 + if self.w.env.difficulty == 3 { 2.0 } else { 0.0 } + if long == 60 { 2.0 } else { 0.0 };
                    let by = Harm::from(damage::INDIRECT_MAGIC, self.e);
                    let e = &mut *self.e;
                    self.w.with_entity(t, |w, t| {
                        w.strikes(e, t);
                        w.lending(e, |w| t.hurt(w, by, n))
                    });
                    strike(self.e, self.w, t);
                    self.e.m().target = None;
                }
            }
            Goal::TakeBlock => {
                let mut r = |by: f64, wide: f64| (by + self.e.rng.next_double() * wide).floor() as i32;
                let p = self.e.pos;
                let q = BlockPos::new(r(p[0] - 2.0, 4.0), r(p[1], 3.0), r(p[2] - 2.0, 4.0));
                let s = self.w.get(q);
                if !s.tag(T::EndermanHoldable) {
                    return;
                }
                let b = self.e.block();
                let from = [b.x as f64 + 0.5, q.y as f64 + 0.5, b.z as f64 + 0.5];
                if self.w.trace(from, q.center(), Aim::Outline, Mover3::of(self.e)).is_some_and(|h| h.block == q) && self.w.may_change(self.e, q, s.fluid_block()) {
                    self.w.remove(q, false);
                    self.w.notice_by(vs_data::ids::game_event::BLOCK_DESTROY, q, self.e);
                    self.e.m().carries = Some(default_state(s.block()));
                }
            }
            Goal::LeaveBlock => {
                let mut r = |by: f64| (by + self.e.rng.next_double() * 2.0).floor() as i32;
                let p = self.e.pos;
                let q = BlockPos::new(r(p[0] - 1.0), r(p[1]), r(p[2] - 1.0));
                let Some(s) = self.e.m().carries else { return };
                let below = self.w.get(q.rel(Dir::Down));
                let s = self.w.fit(s, q);
                let c = q.corner();
                let free = !self.w.entities.any(&[c[0], c[1], c[2], c[0] + 1.0, c[1] + 1.0, c[2] + 1.0], |_| true);
                if self.w.get(q).is_air() && !below.is(block::BEDROCK) && crate::blocks::full_collision(below) && self.w.can_survive(s, q) && free && self.w.may_change(self.e, q, s) {
                    self.w.set_all(q, s);
                    self.w.notice_by(vs_data::ids::game_event::BLOCK_PLACE, q, self.e);
                    self.e.m().carries = None;
                }
            }
            Goal::Stare => {
                if let Some(t) = m.who {
                    let at = self.eyes_of(t);
                    self.c.look_at(self.e, at);
                }
            }
            Goal::StaredAt => self.stalk(m),
            _ => {}
        }
    }

    fn tilt(&self) -> f32 {
        self.e.info().mob.as_ref().map_or(40.0, |m| m.head_pitch)
    }

    fn fight(&mut self, m: &mut Memo, speed: f64, chase: bool) {
        let Some(t) = self.target() else { return };
        self.watch(t, 30.0, 30.0);
        m.path = (m.path - 1).max(0);
        let at = self.w.entities.get(t).map_or([0.0; 3], |t| t.pos);
        if m.path <= 0
            && (chase || self.c.sees(self.w, self.e, t))
            && (m.at == [0.0; 3] || dist2(at, m.at) >= 1.0 || self.e.rng.next_float() < 0.05)
        {
            m.at = at;
            m.path = 4 + self.e.rng.next_int_bounded(7);
            let d = self.far(t);
            m.path += if d > 1024.0 { 10 } else if d > 256.0 { 5 } else { 0 };
            if !self.c.to_entity(self.e, self.w, t, 0, speed) {
                m.path += 15;
            }
        }
        m.a = (m.a - 1).max(0);
        if m.a <= 0 && in_reach(self.w, self.e, t) && self.c.sees(self.w, self.e, t) {
            m.a = if self.e.kind == entity::FROSTBITE { 30 } else { 20 };
            if self.e.kind != entity::POLAR_BEAR {
                self.e.swing(self.w, false, false);
            }
            self.e.m().mark(bit::REARING, false);
            strike(self.e, self.w, t);
            if self.e.kind == entity::FOX {
                self.noise(sound::ENTITY_FOX_BITE);
            }
        } else if self.e.kind == entity::POLAR_BEAR {
            // It stands up and roars before it strikes.
            let wide = self.w.entities.get(t).map_or(0.0, |t| t.width) as f64 + 3.0;
            if self.far(t) >= wide * wide {
                m.a = 20;
                self.e.m().mark(bit::REARING, false);
            } else {
                if m.a <= 0 {
                    m.a = 20;
                    self.e.m().mark(bit::REARING, false);
                }
                if m.a <= 10 {
                    self.e.m().mark(bit::REARING, true);
                    if self.e.ticks >= m.b {
                        m.b = self.e.ticks + 40;
                        let pitch = self.e.spread() * 0.2 + 1.0;
                        self.e.sound(self.w, sound::ENTITY_POLAR_BEAR_WARNING, 1.0, pitch);
                    }
                }
            }
        }
    }

    /// `RangedZombie.shouldDoRangedAttack`: whether it rather throws, as long as the target is at least so far away.
    fn keeps_apart(&mut self, least: f64) -> bool {
        if !self.holds(item::ICE_BALL) {
            return false;
        }
        let Some(t) = self.target() else { return false };
        let d = self.far(t);
        if d > 256.0 {
            return false;
        }
        if d >= least {
            return true;
        }
        if in_reach(self.w, self.e, t) {
            return false;
        }
        let Some(at) = self.w.entities.get(t).map(Entity::block) else { return false };
        // Also from close by at somebody it cannot get to.
        let lost = |p: &Path| p.target == at && !p.reached;
        match &self.c.nav.path {
            Some(p) => lost(p),
            None => self.c.plan(self.e, self.w, at, 0).as_ref().is_some_and(lost),
        }
    }

    fn graze(&mut self) {
        let p = self.e.block();
        let here = self.w.get(p).tag(T::EdibleForSheep);
        let below = p.rel(Dir::Down);
        if !here && !self.w.get(below).is(block::GRASS_BLOCK) {
            return;
        }
        if self.w.env.rules.mob_griefing {
            if here {
                self.w.destroy(p, false);
            } else {
                self.e.shatter(self.w, below, default_state(block::GRASS_BLOCK));
                self.w.set(below, default_state(block::DIRT), flag::CLIENTS);
            }
        }
        self.w.notice_at(vs_data::ids::game_event::EAT, self.e.pos, self.e, None);
        if !self.e.has_bit(bit::SHEARED) || self.w.rare_ok(Some(&mut *self.e), Rare::Regrow, |_, e| e.map_or_else(rare::some, rare::about)) {
            self.e.m().mark(bit::SHEARED, false);
        }
        let x = self.e.m();
        if x.age < 0 {
            mob::age_up(self.e, self.w, 60, false);
        }
    }

    fn shoot_bow(&mut self, m: &mut Memo, speed: f64, wait: i32, far: f64) {
        // a: ticks until the next shot, b: how long it has seen the target, c: strafing time and direction.
        let Some(t) = self.target() else { return };
        let d = self.far(t);
        let sees = self.c.sees(self.w, self.e, t);
        if sees != (m.b > 0) {
            m.b = 0;
        }
        m.b += if sees { 1 } else { -1 };
        let (r2, mut side, mut back) = (far * far, m.at[0] > 0.0, m.at[1] > 0.0);
        if d <= r2 && m.b >= 20 {
            self.c.halt();
            m.c += 1;
        } else {
            self.c.to_entity(self.e, self.w, t, 1, speed);
            m.c = -1;
        }
        if m.c >= 20 {
            side ^= (self.e.rng.next_float() as f64) < 0.3;
            back ^= (self.e.rng.next_float() as f64) < 0.3;
            m.c = 0;
        }
        if m.c > -1 {
            if d > r2 * 0.75 {
                back = false;
            } else if d < r2 * 0.25 {
                back = true;
            }
            self.c.step = Step::Strafe;
            self.c.strafe = (if back { -0.5 } else { 0.5 }, if side { 0.5 } else { -0.5 });
            let at = self.eyes_of(t);
            face(self.e, at, 30.0, 30.0);
        } else {
            self.watch(t, 30.0, 30.0);
        }
        m.at = [side as i32 as f64, back as i32 as f64, 0.0];
        let held = self.e.living.as_ref().and_then(|l| l.using.as_ref()).map(|u| u.total - u.left);
        match held {
            Some(_) if !sees && m.b < -60 => self.drop_item_use(),
            Some(n) if sees && n >= 20 => {
                self.drop_item_use();
                let f = n as f32 / 20.0;
                throw_at(self.e, self.w, t, ((f * f + f * 2.0) / 3.0).min(1.0));
                let hard = self.w.env.difficulty == 3;
                m.a = if hard || self.e.kind == entity::ILLUSIONER { wait } else { wait + 20 };
            }
            Some(_) => {}
            None => {
                m.a -= 1;
                if m.a <= 0 && m.b >= -60 {
                    self.raise(item::BOW);
                }
            }
        }
    }

    fn drop_item_use(&mut self) {
        if let Some(l) = &mut self.e.living {
            l.using = None;
        }
    }

    fn raise(&mut self, i: u16) {
        let off = !self.e.gear(Gear::Hand).is(i);
        let stack = self.e.gear(if off { Gear::OffHand } else { Gear::Hand }).clone();
        if let Some(l) = &mut self.e.living {
            l.using = Some(super::living::Using { off_hand: off, left: 72000, total: 72000, stack });
        }
    }

    fn shoot_crossbow(&mut self, m: &mut Memo, speed: f64, far: f64) {
        // a: 0 empty, 1 loading, 2 loaded. b: how long it has seen the target. c: ticks until it shoots.
        let Some(t) = self.target() else { return };
        let sees = self.c.sees(self.w, self.e, t);
        if sees != (m.b > 0) {
            m.b = 0;
        }
        m.b += if sees { 1 } else { -1 };
        let moves = (self.far(t) > far * far || m.b < 5) && m.c == 0;
        if moves {
            m.path -= 1;
            if m.path <= 0 {
                self.c.to_entity(self.e, self.w, t, 1, if m.a == 0 { speed } else { speed * 0.5 });
                m.path = 20 + self.e.rng.next_int_bounded(21);
            }
        } else {
            m.path = 0;
            self.c.halt();
        }
        self.watch(t, 30.0, 30.0);
        match m.a {
            0 if !moves => {
                self.raise(item::CROSSBOW);
                self.e.m().mark(bit::BUSY, true);
                m.a = 1;
            }
            1 => {
                let held = self.e.living.as_ref().and_then(|l| l.using.as_ref()).map(|u| u.total - u.left);
                let quick = self.e.gear(Gear::Hand).enchantment(Some(ENCHANTS.quick_charge));
                match held {
                    None => m.a = 0,
                    Some(n) if n >= 25 - 5 * quick => {
                        self.drop_item_use();
                        self.e.m().mark(bit::BUSY, false);
                        m.a = 2;
                        m.c = 20 + self.e.rng.next_int_bounded(20);
                    }
                    _ => {}
                }
            }
            2 if m.c > 0 => m.c -= 1,
            2 if sees => {
                throw_at(self.e, self.w, t, 1.0);
                m.a = 0;
            }
            _ => {}
        }
    }

    /// Jumps to an owner who is far away.
    fn catch_up(&mut self, owner: i32) {
        if catch_up(self.e, self.w, owner) {
            self.c.halt();
        }
    }

    fn blaze(&mut self, m: &mut Memo) {
        // a: ticks until the next step, b: step of the attack, c: how long the target is hidden.
        let Some(t) = m.who else { return };
        m.a -= 1;
        let sees = self.c.sees(self.w, self.e, t);
        m.c = if sees { 0 } else { m.c + 1 };
        let d = self.far(t);
        let far = range(self.e);
        let at = self.w.entities.get(t).map_or([0.0; 3], |t| t.pos);
        if d < 4.0 {
            if sees {
                if m.a <= 0 {
                    m.a = 20;
                    strike(self.e, self.w, t);
                }
                self.c.go(at, 1.0);
            }
        } else if d < far * far && sees {
            if m.a <= 0 {
                m.b += 1;
                match m.b {
                    1 => {
                        m.a = 60;
                        self.e.m().mark(bit::BUSY, true);
                    }
                    2..=4 => m.a = 6,
                    _ => {
                        m.a = 100;
                        m.b = 0;
                        self.e.m().mark(bit::BUSY, false);
                    }
                }
                if m.b > 1 {
                    let wide = d.sqrt().sqrt() * 0.5;
                    self.w.level_event(None, 1018, self.e.block(), 0);
                    let e = &mut *self.e;
                    let from = [e.pos[0], e.pos[1] + e.height as f64 * 0.5 + 0.5, e.pos[2]];
                    let aim = self.w.entities.get(t).map_or(from, |t| [t.pos[0], t.pos[1] + t.height as f64 * 0.5, t.pos[2]]);
                    let v = sub(aim, [e.pos[0], e.pos[1] + e.height as f64 * 0.5, e.pos[2]]);
                    let way = [e.rng.triangle(v[0], 2.297 * wide), v[1], e.rng.triangle(v[2], 2.297 * wide)];
                    shot::fireball(self.w, entity::SMALL_FIREBALL, from, way, Some(self.e.id), 1.0);
                }
            }
            self.watch(t, 10.0, 10.0);
        } else if m.c < 5 {
            self.c.go(at, 1.0);
        }
    }

    /// An enderman that was looked at.
    fn stalk(&mut self, m: &mut Memo) {
        let Some(t) = m.who else { return };
        if m.b == 0 {
            m.a -= 1;
            if m.a <= 0 {
                m.b = 1;
                set_target(self.e, self.w, Some(t));
            }
            return;
        }
        if self.e.vehicle.is_some() {
            return;
        }
        let d = self.far(t);
        if self.stared_at(t) {
            if d < 16.0 && grudge::blink(self.e, self.w) {
                self.c.halt();
            }
            m.c = 0;
        } else if d > 256.0 {
            m.c += 1;
            if m.c > half(30) {
                let eyes = self.w.entities.get(t).map_or([0.0; 3], Entity::eyes);
                if grudge::close_in(self.e, self.w, eyes) {
                    self.c.halt();
                    m.c = 0;
                }
            }
        }
    }
}

fn mates(kind: u16) -> Vec<u16> {
    match kind {
        entity::HORSE | entity::DONKEY => vec![entity::HORSE, entity::DONKEY],
        _ => vec![kind],
    }
}

/// Whether one of its goals is at work.
fn doing(e: &Entity, f: impl Fn(&Goal) -> bool) -> bool {
    let (Some(p), Some(m)) = (&PLANS[e.kind as usize], mob::of(e).and_then(|m| m.brain.mind.as_ref())) else { return false };
    p.goals.iter().zip(&m.goals).any(|(p, m)| m.on && f(&p.goal))
}

/// `isPanicking`.
pub fn panics(e: &Entity) -> bool {
    doing(e, |g| matches!(g, Goal::Panic { .. })) || wild::has_habits(e.kind) && e.living.as_ref().and_then(|l| l.last_harm).is_some_and(|h| e.ticks - h.1 <= 40)
}

/// Pushes a pig or strider forward for a while, unless something does already.
pub fn boost(e: &mut Entity) -> bool {
    if e.m().swell_dir == 1 {
        return false;
    }
    let n = e.rng.next_int_bounded(561) + 140;
    let m = e.m();
    (m.swell_dir, m.swell, m.clock) = (1, 0, n);
    true
}

/// `isWithinMeleeAttackRange`.
fn in_reach(w: &World, e: &Entity, t: i32) -> bool {
    let Some(t) = w.entities.get(t) else { return false };
    let mut b = e.aabb();
    if let Some(v) = e.vehicle.and_then(|v| w.entities.get(v)) {
        let v = v.aabb();
        (b[0], b[2], b[3], b[5]) = (b[0].min(v[0]), b[2].min(v[2]), b[3].max(v[3]), b[5].max(v[5]));
    }
    let far = 2.04f32.sqrt() as f64 - 0.6f32 as f64;
    overlap(&inflate(b, [far, 0.0, far]), &t.aabb())
}

/// `doHurtTarget`: a mob hits somebody.
pub fn strike(e: &mut Entity, w: &mut World, t: i32) -> bool {
    use entity::*;
    let mut n = e.attr(attr::ATTACK_DAMAGE) as f32;
    let kind = if e.kind == BEE { damage::STING } else { damage::MOB_ATTACK };
    match e.kind {
        CREEPER => return true,
        HOGLIN | ZOGLIN => {
            e.event(w, 4);
            let pitch = e.spread() * 0.2 + if e.is_baby() { 1.5 } else { 1.0 };
            e.sound(w, if e.kind == HOGLIN { sound::ENTITY_HOGLIN_ATTACK } else { sound::ENTITY_ZOGLIN_ATTACK }, 1.0, pitch);
            nether::has_hit(e, w, t);
            if !e.is_baby() && n as i32 > 0 {
                n = n / 2.0 + e.rng.next_int_bounded(n as i32) as f32;
            }
        }
        IRON_GOLEM | RAVAGER => {
            if let Some(b) = crate::raid::band_mut(e) {
                b.hit = 10;
            }
            e.event(w, 4);
            let s = if e.kind == RAVAGER { sound::ENTITY_RAVAGER_ATTACK } else { sound::ENTITY_IRON_GOLEM_ATTACK };
            e.sound(w, s, 1.0, 1.0);
            if e.kind == IRON_GOLEM && n as i32 > 0 {
                n = n / 2.0 + e.rng.next_int_bounded(n as i32) as f32;
            }
        }
        _ => {}
    }
    let tool = e.gear(Gear::Hand).clone();
    let by = Harm::from(kind, e);
    let throws = matches!(e.kind, HOGLIN | ZOGLIN);
    let push = if throws { 0.0 } else { e.attr(attr::ATTACK_KNOCKBACK) };
    let yaw = (e.yaw * (std::f32::consts::PI / 180.0)) as f64;
    let level = w.env.difficulty;
    let hit = w.with_entity(t, |w, t| {
        let push = crate::combat::shove(w, &tool, t, e, &by, push as f32) as f64;
        let n = n + crate::combat::bonus_by(w, &tool, t, e, &by, n);
        w.strikes(e, t);
        let hit = w.lending(e, |w| t.hurt(w, by, n));
        if e.kind == RAVAGER && t.living.as_ref().is_some_and(|l| l.blocked_at == t.ticks) {
            crate::raid::blocked(e, w, t);
        }
        if throws && !e.is_baby() && (hit || t.living.as_ref().is_some_and(|l| l.blocked_at == t.ticks)) {
            nether::throw(e, t);
        }
        if !hit {
            return false;
        }
        if push > 0.0 {
            t.knock_by(w, &by, push * 0.5, mth::sin(yaw) as f64, -mth::cos(yaw) as f64, n, true);
            e.vel = [e.vel[0] * 0.6, e.vel[1], e.vel[2] * 0.6];
        }
        if e.kind == IRON_GOLEM {
            t.vel[1] += 0.4f32 as f64 * (1.0 - t.attr(attr::KNOCKBACK_RESISTANCE)).max(0.0);
        }
        crate::combat::after_hit(w, e, t, &tool, &by);
        let bad = |t: &mut Entity, w: &mut World, k: u8, secs: i32| {
            if secs > 0 {
                crate::rare::because("attack", || t.add_effect(w, k, secs * 20, 0));
            }
        };
        match e.kind {
            ZOMBIE | ZOMBIE_VILLAGER | HUSK | DROWNED | FROSTBITE => {
                let d = mob::local_difficulty(w);
                if tool.is_empty() && e.fire > 0 && e.rng.next_float() < d * 0.3 {
                    t.kindle(w, 40 * d as i32, "attack", Some(crate::plugins::being(e)));
                }
                if e.kind == HUSK && tool.is_empty() {
                    crate::rare::because("attack", || t.add_effect(w, effect::HUNGER, 140 * d as i32, 0));
                }
                if e.kind == FROSTBITE {
                    crate::rare::because("attack", || t.add_effect(w, effect::FREEZING, 60, 0));
                }
            }
            CAVE_SPIDER => bad(t, w, effect::POISON, [0, 0, 7, 15][level.clamp(0, 3) as usize]),
            BEE => bad(t, w, effect::POISON, [0, 0, 10, 18][level.clamp(0, 3) as usize]),
            WITHER_SKELETON => bad(t, w, effect::WITHER, 10),
            _ => {}
        }
        true
    });
    let hit = hit == Some(true);
    if hit {
        if let Some(l) = &mut e.living {
            l.last_target = Some(t);
            l.last_target_at = e.ticks;
        }
        habits::has_bitten(e, w);
        if e.kind == BEE {
            let m = e.m();
            m.mark(bit::STUNG, true);
            (m.target, m.anger) = (None, 0);
            e.sound(w, sound::ENTITY_BEE_STING, 1.0, 1.0);
        }
    }
    hit
}

/// `performRangedAttack` of the various shooters.
fn throw_at(e: &mut Entity, w: &mut World, t: i32, power: f32) {
    use entity::*;
    if e.kind == WITHER {
        return wither::shoot_at(e, w, 0, t);
    }
    let Some((at, eye, height)) = w.entities.get(t).map(|t| (t.pos, t.eyes(), t.height as f64)) else { return };
    let from = [e.pos[0], e.pos[1] + e.eye as f64 - 0.1f32 as f64, e.pos[2]];
    let d = sub(at, e.pos);
    let flat = flat2(d).sqrt();
    let wild = (14 - w.env.difficulty * 4) as f32;
    let pitch = 1.0 / (e.rng.next_float() * 0.4 + 0.8);
    match e.kind {
        SNOW_GOLEM => {
            let mut s = shot::make(w, from, &Stack::new(item::SNOWBALL, 1), Some(e.id));
            let y = eye[1] - 1.1f32 as f64 - from[1];
            shot::aim(&mut s, [d[0], y + flat * 0.2f32 as f64, d[2]], 1.6, 12.0);
            e.sound(w, sound::ENTITY_SNOW_GOLEM_SHOOT, 1.0, 0.4 * pitch);
            w.add_entity(s);
        }
        LLAMA | TRADER_LLAMA => {
            let mut s = Entity::new(w, LLAMA_SPIT, from, Body::Shot(Box::default()));
            if let Some(x) = shot::of_mut(&mut s) {
                x.owner = Some(e.id);
            }
            shot::aim(&mut s, [d[0], at[1] + height / 3.0 - from[1] + flat * 0.2f32 as f64, d[2]], 1.5, 10.0);
            e.sound(w, sound::ENTITY_LLAMA_SPIT, 1.0, pitch);
            w.add_entity(s);
        }
        WITCH => {
            let hurt = w.entities.get(t).and_then(|t| t.living.as_ref()).map_or(0.0, |l| l.health);
            let has = |w: &World, k| w.entities.get(t).is_some_and(|t| t.effect(k).is_some());
            let friend = w.entities.get(t).is_some_and(|t| crate::raid::is_raider(t.kind));
            let kind = if friend {
                e.m().target = None;
                if hurt <= 4.0 { "healing" } else { "regeneration" }
            } else if flat >= 8.0 && !has(w, effect::SLOWNESS) {
                "slowness"
            } else if hurt >= 8.0 && !has(w, effect::POISON) {
                "poison"
            } else if flat <= 3.0 && !has(w, effect::WEAKNESS) && e.rng.next_float() < 0.25 {
                "weakness"
            } else {
                "harming"
            };
            let Some(p) = data().entry("potion", kind) else { return };
            let bottle = Stack::new(item::SPLASH_POTION, 1).with_potion(p);
            let mut s = shot::make(w, from, &bottle, Some(e.id));
            shot::aim(&mut s, [d[0], eye[1] - 1.1f32 as f64 - from[1] + flat * 0.2, d[2]], if flat <= 2.0 { 0.45 } else { 0.75 }, wild);
            e.sound(w, sound::ENTITY_WITCH_THROW, 1.0, pitch);
            w.add_entity(s);
        }
        FROSTBITE => {
            let held = e.gear(Gear::Hand);
            let ball = if held.is(item::ICE_BALL) { held.clone() } else { Stack::new(item::ICE_BALL, 1) };
            let mut s = shot::make(w, from, &ball, Some(e.id));
            shot::aim(&mut s, [d[0], at[1] + height / 3.0 - from[1] + flat * (0.03 * 4.0), d[2]], 1.6, wild);
            e.sound(w, sound::ENTITY_FROSTBITE_THROW, 1.0, 0.4 * pitch);
            w.add_entity(s);
            e.swing(w, false, false);
        }
        DROWNED => {
            let held = e.gear(Gear::Hand);
            let trident = if held.is(item::TRIDENT) { held.clone() } else { Stack::new(item::TRIDENT, 1) };
            let mut s = shot::make(w, from, &trident, Some(e.id));
            shot::aim(&mut s, [d[0], at[1] + height / 3.0 - from[1] + flat * (0.05 * 4.0), d[2]], 1.6, wild);
            e.sound(w, sound::ENTITY_DROWNED_SHOOT, 1.0, pitch);
            w.add_entity(s);
        }
        _ => {
            let bow = e.gear(Gear::Hand).clone();
            let mut s = shot::make(w, from, &Stack::new(item::ARROW, 1), Some(e.id));
            shot::arm(&mut s, &bow, false, false);
            if let Some(x) = shot::of_mut(&mut s) {
                x.damage = (power * 2.0) as f64 + e.rng.triangle(w.env.difficulty as f64 * 0.11, 0.57425);
                let tip = match e.kind {
                    STRAY => Some(effect::SLOWNESS),
                    BOGGED => Some(effect::POISON),
                    PARCHED => Some(effect::WEAKNESS),
                    _ => None,
                };
                if let Some(k) = tip {
                    let time = if k == effect::POISON { 100 } else { 600 };
                    x.tip.push(super::living::Effect { kind: k, time, level: 0, ambient: false, visible: true });
                }
            }
            if e.kind == WITHER_SKELETON {
                s.fire = 2000;
            }
            shot::aim(&mut s, [d[0], at[1] + height / 3.0 - from[1] + flat * (0.05 * 4.0), d[2]], 1.6, wild);
            let snd = if bow.is(item::CROSSBOW) { sound::ITEM_CROSSBOW_SHOOT } else { sound::ENTITY_SKELETON_SHOOT };
            e.sound(w, snd, 1.0, pitch);
            w.add_entity(s);
        }
    }
}

// ---- thinking ----

fn think(e: &mut Entity, w: &mut World) {
    if sulfur::full(e) {
        e.m().brain.mind = None;
        return sulfur::rest(e);
    }
    let Some(plans) = PLANS[e.kind as usize].as_ref() else { return };
    let mut mind = e.m().brain.mind.take().unwrap_or_else(|| {
        let ctl = Ctl { face: e.yaw, pace: 0.1, ..Ctl::default() };
        let memos = |l: &[Plan]| vec![Memo::default(); l.len()];
        Box::new(Mind { ctl, goals: memos(&plans.goals), targets: memos(&plans.targets), locks: [None; 3], target_lock: None })
    });
    let m = &mut *mind;
    m.ctl.seen.clear();
    e.m().idle += 1;
    if std::mem::take(&mut e.m().brain.halt) {
        m.ctl.halt();
    }
    let mut lock = [m.target_lock, None, None];
    let whole = (e.ticks + e.id) % 2 == 0 || e.ticks <= 1;
    let mut t = Turn { c: &mut m.ctl, e: &mut *e, w };
    if more::tick(&mut t) || t.e.removed || t.e.is_dead() {
        if let Some(l) = &mut e.living {
            (l.jumping, l.input) = (false, [0.0; 3]);
        }
        e.m().brain.mind = Some(mind);
        return;
    }
    if let Some((to, speed)) = t.e.m().brain.called.take() {
        t.c.to(t.e, t.w, to, speed);
    }
    let ridden = t.e.riders.first().and_then(|r| t.w.entities.get(*r)).is_some_and(|r| r.player().is_none() && mob::of(r).is_some());
    let boat = t.e.vehicle.and_then(|v| t.w.entities.get(v)).is_some_and(Entity::is_boat);
    let taken = t.e.m().brain.off;
    let off = if ridden { MOVE | JUMP | LOOK } else if boat { JUMP } else { 0 } | taken;
    if whole {
        select(&mut t, &plans.targets, &mut m.targets, &mut lock, if taken & TARGET != 0 { 255 } else { 0 }, |_| [true, false, false]);
        select(&mut t, &plans.goals, &mut m.goals, &mut m.locks, off, |f| [f & MOVE != 0, f & LOOK != 0, f & JUMP != 0]);
    } else {
        for (l, s) in [(&plans.targets, &mut m.targets), (&plans.goals, &mut m.goals)] {
            for (p, m) in l.iter().zip(s).filter(|(p, m)| m.on && p.always) {
                t.work(&p.goal, m);
            }
        }
    }
    m.target_lock = lock[0];
    match steers(t.e, t.w).map(|v| v.id) {
        // Whoever rides a mob decides where it goes.
        Some(v) => {
            let c = &mut *t.c;
            t.w.with_entity(v, |w, v| {
                c.tick_nav(v, w);
                if let Some(m) = &mut v.m().brain.mind {
                    (m.ctl.step, m.ctl.want, m.ctl.speed, m.ctl.strafe) = (c.step, c.want, c.speed, c.strafe);
                    m.ctl.jump |= c.jump;
                }
            });
            c.step = Step::Wait;
        }
        None => t.c.tick_nav(t.e, t.w),
    }
    extra(&mut t);
    t.c.tick_move(t.e, t.w);
    if !std::mem::take(&mut t.c.held) {
        t.c.tick_look(t.e);
    }
    let mut jump = std::mem::take(&mut t.c.jump);
    if t.e.kind == entity::RABBIT {
        if jump {
            t.c.start_hop(t.e, t.w);
        }
        jump = t.c.leap.leaping;
    }
    if std::mem::take(&mut t.c.sings) {
        sulfur::hops(t.e, t.w);
    }
    if let Some(l) = &mut e.living {
        l.jumping = jump;
    }
    e.m().brain.mind = Some(mind);
}

/// `GoalSelector.tick`.
fn select(t: &mut Turn, plans: &[Plan], memos: &mut [Memo], locks: &mut [Option<u8>; 3], off: u8, slots: fn(u8) -> [bool; 3]) {
    for (p, m) in plans.iter().zip(memos.iter_mut()) {
        if m.on && (p.flags & off != 0 || !t.goes_on(&p.goal, m)) {
            m.on = false;
            t.end(&p.goal, m);
        }
    }
    for l in locks.iter_mut() {
        if l.is_some_and(|i| !memos[i as usize].on) {
            *l = None;
        }
    }
    for i in 0..plans.len() {
        let p = &plans[i];
        if memos[i].on || p.flags & off != 0 {
            continue;
        }
        let need = if p.flags == 0 { [false; 3] } else { slots(p.flags) };
        let free = (0..3).all(|f| !need[f] || locks[f].is_none_or(|h| p.priority < plans[h as usize].priority));
        if !free || !t.wants(&p.goal, &mut memos[i]) {
            continue;
        }
        for f in (0..3).filter(|f| need[*f]) {
            if let Some(h) = locks[f].replace(i as u8).map(usize::from).filter(|h| memos[*h].on) {
                memos[h].on = false;
                t.end(&plans[h].goal, &mut memos[h]);
            }
        }
        memos[i].on = true;
        t.begin(&p.goal, &mut memos[i]);
    }
    for (p, m) in plans.iter().zip(memos).filter(|(_, m)| m.on) {
        t.work(&p.goal, m);
    }
}

/// `customServerAiStep` and movement that follows no goal.
fn extra(t: &mut Turn) {
    if t.e.kind == entity::VILLAGER {
        return t.villager_mind();
    }
    use entity::*;
    let Turn { c, e, w } = t;
    match e.kind {
        RABBIT => c.tick_hops(e, w),
        SQUID | GLOW_SQUID => {
            c.phase += c.pace;
            if c.phase > std::f32::consts::TAU {
                c.phase -= std::f32::consts::TAU;
                if e.rng.next_int_bounded(10) == 0 {
                    c.pace = 1.0 / (e.rng.next_float() + 1.0) * 0.2;
                }
                e.event(w, 19);
            }
            if e.in_water() {
                if c.phase < std::f32::consts::PI {
                    if c.phase / std::f32::consts::PI > 0.75 {
                        e.vel = c.drift;
                    }
                } else {
                    e.vel = scale(e.vel, 0.9);
                }
                let v = e.vel;
                if let Some(l) = &mut e.living {
                    l.body_yaw += (-(mth::atan2(v[0], v[2]) as f32).to_degrees() - l.body_yaw) * 0.1;
                    e.yaw = l.body_yaw;
                }
            } else {
                e.vel = [0.0, (e.vel[1] - e.gravity()) * 0.98f32 as f64, 0.0];
            }
        }
        BAT => bat(c, e, w),
        BLAZE => {
            c.wet -= 1;
            if c.wet <= 0 {
                c.wet = 100;
                c.phase = e.rng.triangle(0.5, 6.891) as f32;
            }
            let up = alive(w, e.m().target).is_some_and(|t| t.eyes()[1] > e.eyes()[1] + c.phase as f64);
            if up {
                e.vel[1] += (0.3f32 as f64 - e.vel[1]) * 0.3f32 as f64;
                e.needs_sync = true;
            }
        }
        ENDERMAN => {
            grudge::shuns_light(e, w);
        }
        SPIDER | CAVE_SPIDER => {
            let on = e.hit_wall;
            e.m().mark(bit::CLIMBING, on);
        }
        _ => {}
    }
}

fn bat_may(e: &mut Entity, w: &mut World, awake: bool) -> bool {
    w.rare_ok(Some(e), Rare::Bat, |_, e| Event { number: awake as i32 as f64, ..e.map_or_else(rare::some, rare::about) })
}

fn bat(c: &mut Ctl, e: &mut Entity, w: &mut World) {
    let p = e.block();
    let up = p.rel(Dir::Up);
    if e.has_bit(bit::RESTING) {
        let near = w.nearest_player(e.pos, 4.0).is_some();
        if (!w.get(up).conductor() || near) && bat_may(e, w, true) {
            e.m().mark(bit::RESTING, false);
            w.level_event(None, 1025, p, 0);
        } else {
            if e.rng.next_int_bounded(200) == 0 {
                e.head = e.rng.next_int_bounded(360) as f32;
            }
            e.vel = [0.0; 3];
            e.pos[1] = p.y as f64 + 1.0 - e.height as f64;
        }
        return;
    }
    let goal = c.nav.door;
    let bad = goal.is_none_or(|g| !w.get(g).is_air() || g.y <= w.low() || dist2(g.center(), e.pos) < 4.0);
    if bad || e.rng.next_int_bounded(30) == 0 {
        let mut r = |n: i32| e.rng.next_int_bounded(n) - e.rng.next_int_bounded(n);
        let (x, z) = (r(7), r(7));
        c.nav.door = Some(p.add(x, e.rng.next_int_bounded(6) - 2, z));
    }
    let g = c.nav.door.unwrap_or(p);
    let d = [g.x as f64 + 0.5 - e.pos[0], g.y as f64 + 0.1 - e.pos[1], g.z as f64 + 0.5 - e.pos[2]];
    let sign = |v: f64| if v == 0.0 { 0.0 } else { v.signum() };
    e.vel[0] += (sign(d[0]) * 0.5 - e.vel[0]) * 0.1f32 as f64;
    e.vel[1] += (sign(d[1]) * 0.7f32 as f64 - e.vel[1]) * 0.1f32 as f64;
    e.vel[2] += (sign(d[2]) * 0.5 - e.vel[2]) * 0.1f32 as f64;
    e.vel[1] *= 0.6;
    e.yaw = yaw_of(e.vel[0], e.vel[2]);
    set_speed(e, 0.5);
    if e.rng.next_int_bounded(100) == 0 && w.get(up).conductor() && bat_may(e, w, false) {
        e.m().mark(bit::RESTING, true);
    }
}

// ---- the tick of a mob ----

pub fn tick(e: &mut Entity, w: &mut World) {
    let stood = e.on_ground;
    let old = w.heeds(On::Target).then(|| mob::of(e).and_then(|m| m.target));
    let way = rare::on(Rare::Way).then(|| heads_for(e));
    tick_mob(e, w);
    if let Some(old) = way
        && let Some(to) = heads_for(e).filter(|n| Some(*n) != old)
    {
        let by = mob::of(e).and_then(|m| m.target).and_then(|t| w.entities.get(t)).filter(|t| t.block() == to).map(crate::plugins::being);
        let ev = Event { by, to: Some(rare::spot(w, to.corner())), ..rare::about(e) };
        if w.rare(Some(&mut *e), Rare::Way, ev).is_none() {
            stop(e);
        }
    }
    if let Some(old) = old
        && let Some(new) = mob::of(e).and_then(|m| m.target).filter(|n| Some(*n) != old)
        && let Some(by) = w.entities.get(new).map(crate::plugins::being)
        && !crate::plugins::agreed(e, w, On::Target, crate::plugins::being(e), Some(by), "")
    {
        e.m().target = None;
    }
    if sulfur::is_cube(e.kind) && e.on_ground && !stood && !e.removed {
        sulfur::lands(e, w);
    }
}

fn tick_mob(e: &mut Entity, w: &mut World) {
    e.leave_souls(w);
    if e.kind == entity::ARMOR_STAND {
        e.base_tick(w);
        e.tick_living(w);
        if !e.removed {
            e.ease_off();
            // Those without weight stay wherever they are put.
            e.no_physics = e.is_marker() || e.flags.no_gravity || e.is_ghost();
            e.tick_movement(w);
        }
        e.check_gear(w);
        return;
    }
    if e.kind == entity::ENDER_DRAGON {
        return dragon::tick(e, w);
    }
    if mob::vanishes(e, w) {
        e.removed = true;
        return;
    }
    if e.kind == entity::SULFUR_CUBE && sulfur::burn(e, w) {
        return;
    }
    e.base_tick(w);
    match e.kind {
        entity::SHULKER => shulker::settle(e),
        entity::STRIDER => nether::stride(e, w, true),
        entity::WITHER if !e.is_dead() => wither::chase(e, w),
        entity::BLAZE if !e.on_ground && e.vel[1] < 0.0 => e.vel[1] *= 0.6,
        _ => {}
    }
    let live = !e.is_dead();
    let every = e.info().mob.as_ref().map_or(80, |m| m.ambient_interval);
    if live {
        let n = e.rng.next_int_bounded(1000);
        let m = e.m();
        let quiet = m.quiet;
        m.quiet += 1;
        if n < quiet {
            m.quiet = -every;
            if !e.has_bit(bit::RESTING) || e.rng.next_int_bounded(4) == 0 {
                e.voice(w, Voice::Ambient);
            }
        }
    }
    if e.kind == vs_data::ids::entity::WARDEN {
        warden::always(e, w);
    }
    e.tick_living(w);
    if e.removed {
        return;
    }
    if e.kind == entity::CREEPER && live && swell(e, w) {
        return;
    }
    super::lead::tick(e, w);
    if let Some(l) = &mut e.living
        && let Some(u) = &mut l.using
    {
        u.left -= 1;
        if !u.stack.info().components["minecraft:kinetic_weapon"].is_null() {
            let (s, held) = (u.stack.clone(), u.total - u.left);
            crate::spear::charge(e, w, &s, false, held);
        }
    }
    let driver = super::vehicle::driver(e, w);
    if driver.is_none() && !e.has_bit(bit::NO_AI) {
        e.ease_off();
    }
    if !live || e.has_bit(bit::NO_AI) {
        if let Some(l) = &mut e.living {
            (l.jumping, l.input) = (false, [0.0; 3]);
        }
    } else if driver.is_none() {
        own::before(e, w);
        if wild::has_habits(e.kind) {
            wild::tick(e, w);
        }
        if e.has_bit(bit::UNAWARE) || crate::raid::frozen(e) || rears(e) && e.m().bits & (bit::EATING | bit::REARING) != 0 {
            if let Some(l) = &mut e.living {
                (l.jumping, l.input) = (false, [0.0; 3]);
            }
        } else {
            think(e, w);
        }
    }
    if driver.is_some() {
        // The rider's client decides where it goes.
        e.touch_blocks(w);
        e.tick_frost(w);
        e.push_others(w);
        let steered = matches!(e.kind, entity::PIG | entity::STRIDER);
        let ahead = driver.and_then(|d| w.entities.get(d)).and_then(|d| d.living.as_ref()).is_some_and(|l| l.input[2] > 0.0);
        if !ahead {
            e.m().gallop = 0;
        }
        let m = e.m();
        if steered && m.swell_dir == 1 {
            // How long the push from a carrot or fungus on a stick lasts.
            m.swell += 1;
            if m.swell - 1 > m.clock {
                (m.swell_dir, m.clock) = (0, 0);
            }
        }
    } else if !e.has_bit(bit::NO_AI) {
        e.no_physics = e.kind == entity::VEX || e.is_ghost();
        e.tick_movement(w);
        e.no_physics = e.is_ghost();
    } else {
        // It stands still, but the world goes on around it.
        e.touch_blocks(w);
        e.tick_frost(w);
        e.push_others(w);
    }
    if e.removed {
        return;
    }
    if live {
        after(e, w);
    }
    e.check_gear(w);
    let mut mind = e.m().brain.mind.take();
    if let Some(m) = &mut mind {
        m.ctl.tick_body(e);
    }
    if e.m().brain.mind.is_none() {
        e.m().brain.mind = mind;
    }
}

/// Creepers. True if it blew up.
fn swell(e: &mut Entity, w: &mut World) -> bool {
    if e.has_bit(bit::LIT) {
        e.m().swell_dir = 1;
    }
    if e.m().swell_dir > 0 && e.m().swell == 0 {
        e.sound(w, sound::ENTITY_CREEPER_PRIMED, 1.0, 0.5);
        w.notice_at(vs_data::ids::game_event::PRIME_FUSE, e.pos, e, None);
    }
    let (fuse, radius) = e.whim.as_ref().map_or((30, 3), |w| (w.fuse.unwrap_or(30), w.power.unwrap_or(3)));
    let m = e.m();
    m.swell = (m.swell + m.swell_dir).max(0);
    if m.swell < fuse {
        return false;
    }
    let power = radius as f32 * if m.is(bit::CHARGED) { 2.0 } else { 1.0 };
    e.removed = true;
    let at = e.pos;
    let blast = super::tnt::Blast { at, power, source: Some(e.id), side: Some(e.uuid), cause: Some(e.kind), owner: Some(e.id), foe: Some(super::Foe::of(e)), breaks: w.griefing(e.block()), decay: w.env.rules.mob_decay, ..Default::default() };
    w.lending(e, |w| w.explode(&blast));
    let effects = e.living.as_ref().map_or_else(Vec::new, |l| l.effects.clone());
    if !effects.is_empty() {
        super::shot::creeper_cloud(w, at, effects);
    }
    e.part(w);
    true
}

fn in_sun(e: &mut Entity, w: &World) -> bool {
    if !w.env.monsters_burn() {
        return false;
    }
    let b = brightness(w, e.block());
    let wet = e.in_water() || e.in_rain(w) || e.in_powder_snow || e.was_in_powder_snow;
    b > 0.5 && e.rng.next_float() * 30.0 < (b - 0.4) * 2.0 && !wet && w.sees_sky(block_at(e.eyes()))
}

/// Counts down to the next egg or scute, which comes after `n` to twice as many ticks.
fn time_is_up(e: &mut Entity, n: i32) -> bool {
    let new = e.rng.next_int_bounded(n) + n;
    let m = e.m();
    if m.clock <= 0 {
        // The first time.
        m.clock = new;
    }
    m.clock -= 1;
    m.clock == 0
}

/// Sparkles for ten steps of four ticks after something made it grow.
fn show_food(e: &mut Entity, w: &mut World, left: u8) {
    if left % 4 == 0 {
        let at = [e.pos[0] + e.width as f64 * (2.0 * e.rng.next_double() - 1.0), e.pos[1] + e.height as f64 * e.rng.next_double() + 0.5, e.pos[2] + e.width as f64 * (2.0 * e.rng.next_double() - 1.0)];
        w.particles(particle::HAPPY_VILLAGER, at, 1, [0.0; 3], 0.0);
    }
    e.m().brain.fed = left - 1;
}

/// The same after a golden dandelion stopped it from growing, or let it grow again.
fn show_seal(e: &mut Entity, w: &mut World) {
    let left = e.m().brain.sealed;
    if left % 2 == 0 {
        let locked = e.has_bit(bit::AGE_LOCKED);
        let up = e.height as f64 * (1.0 + 0.2 * e.rng.next_double()) + if locked { 0.2 } else { 0.0 };
        let at = [e.pos[0] + e.width as f64 * (2.0 * e.rng.next_double() - 1.0), e.pos[1] + up, e.pos[2] + e.width as f64 * (2.0 * e.rng.next_double() - 1.0)];
        w.particles(if locked { particle::PAUSE_MOB_GROWTH } else { particle::RESET_MOB_GROWTH }, at, 1, [0.0; 3], 0.0);
    }
    e.m().brain.sealed = left - 1;
}

/// `AgeableMob.ageBoundaryReached`, for those who are no longer young.
fn grown_up(e: &mut Entity, w: &mut World) {
    if e.kind == entity::TURTLE && w.env.rules.mob_drops {
        w.let_fall(e, e.pos, Stack::new(item::TURTLE_SCUTE, 1));
    }
    let boat = e.vehicle.and_then(|v| w.entities.get(v)).filter(|v| vs_data::data().entity_tag(vs_data::ids::EntityTag::Boat, v.kind));
    if boat.is_some_and(|b| e.width >= b.width) {
        w.dismount(e);
    }
}

/// Horses that rise on their hind legs.
pub(super) fn rears(e: &Entity) -> bool {
    matches!(e.kind, entity::HORSE | entity::DONKEY | entity::MULE | entity::SKELETON_HORSE | entity::ZOMBIE_HORSE)
}

/// `standIfPossible`.
pub(super) fn rear(e: &mut Entity) {
    if rears(e) {
        let m = e.m();
        m.mark(bit::EATING, false);
        m.mark(bit::REARING, true);
        m.clock = 20;
    }
}

/// Horses heal, graze and rear up now and then.
fn horse(e: &mut Entity, w: &mut World) {
    super::mob::trap(e, w);
    if e.rng.next_int_bounded(900) == 0 {
        e.heal(1.0);
    }
    if rears(e) {
        if !e.has_bit(bit::EATING) && e.riders.is_empty() && e.rng.next_int_bounded(300) == 0 && w.get(e.block().rel(Dir::Down)).is(block::GRASS_BLOCK) {
            e.m().mark(bit::EATING, true);
        }
        if e.has_bit(bit::EATING) {
            e.m().swell += 1;
            if e.m().swell > 50 {
                e.m().swell = 0;
                e.m().mark(bit::EATING, false);
            }
        }
        // `RandomStandGoal`, which counts up from below zero.
        e.m().swell_dir += 1;
        let n = e.m().swell_dir;
        if n > 0 && e.rng.next_int_bounded(1000) < n {
            e.m().swell_dir = -400;
            let still = e.m().bits & (bit::EATING | bit::REARING) != 0;
            if !still && e.rng.next_int_bounded(10) == 0 {
                rear(e);
                e.voice(w, Voice::Ambient);
            }
        }
    }
    if e.m().clock > 0 {
        e.m().clock -= 1;
        if e.m().clock == 0 {
            e.m().mark(bit::REARING, false);
        }
    }
}

/// How long camels and nautiluses rest after a dash.
fn dash(e: &mut Entity, w: &mut World) {
    let swims = matches!(e.kind, entity::NAUTILUS | entity::ZOMBIE_NAUTILUS);
    let wait = e.m().swell_dir;
    if e.has_bit(bit::BUSY) && if swims { wait < 35 } else { wait < 50 && (e.on_ground || e.in_water() || e.in_lava() || e.vehicle.is_some()) } {
        e.m().mark(bit::BUSY, false);
    }
    if wait > 0 {
        e.m().swell_dir = wait - 1;
        if wait == 1 {
            let wet = e.water.eyes;
            match e.kind {
                entity::CAMEL => e.sound(w, sound::ENTITY_CAMEL_DASH_READY, 1.0, 1.0),
                entity::CAMEL_HUSK => e.sound(w, sound::ENTITY_CAMEL_HUSK_DASH_READY, 1.0, 1.0),
                entity::NAUTILUS => e.sound(w, if wet { sound::ENTITY_NAUTILUS_DASH_READY } else { sound::ENTITY_NAUTILUS_DASH_READY_LAND }, 1.0, 1.0),
                _ => e.sound(w, if wet { sound::ENTITY_ZOMBIE_NAUTILUS_DASH_READY } else { sound::ENTITY_ZOMBIE_NAUTILUS_DASH_READY_LAND }, 1.0, 1.0),
            }
        }
    }
}

/// `handleStartJump`: a player lets the animal jump. Its client moves it.
pub fn jumps(e: &mut Entity, w: &mut World) {
    let wet = e.water.eyes;
    let (snd, loud) = match e.kind {
        entity::HORSE | entity::ZOMBIE_HORSE => (sound::ENTITY_HORSE_JUMP, 0.4),
        entity::SKELETON_HORSE => (if e.in_water() { sound::ENTITY_SKELETON_HORSE_JUMP_WATER } else { sound::ENTITY_HORSE_JUMP }, 0.4),
        entity::DONKEY => (sound::ENTITY_DONKEY_JUMP, 0.4),
        entity::MULE => (sound::ENTITY_MULE_JUMP, 0.4),
        entity::CAMEL => (sound::ENTITY_CAMEL_DASH, 1.0),
        entity::CAMEL_HUSK => (sound::ENTITY_CAMEL_HUSK_DASH, 1.0),
        entity::NAUTILUS => (if wet { sound::ENTITY_NAUTILUS_DASH } else { sound::ENTITY_NAUTILUS_DASH_LAND }, 1.0),
        entity::ZOMBIE_NAUTILUS => (if wet { sound::ENTITY_ZOMBIE_NAUTILUS_DASH } else { sound::ENTITY_ZOMBIE_NAUTILUS_DASH_LAND }, 1.0),
        _ => return,
    };
    if !w.rare_ok(Some(&mut *e), Rare::HorseJump, |_, e| e.map_or_else(rare::some, rare::about)) {
        return;
    }
    if rears(e) {
        rear(e);
    } else {
        if wild::lies(e, w) {
            return;
        }
        let rest = if matches!(e.kind, entity::CAMEL | entity::CAMEL_HUSK) { 55 } else { 40 };
        let m = e.m();
        if !m.is(bit::BUSY) && m.swell_dir == 0 {
            m.swell_dir = rest;
        }
        m.mark(bit::BUSY, true);
        w.notice_at(vs_data::ids::game_event::ENTITY_ACTION, e.pos, e, None);
    }
    e.sound(w, snd, loud, 1.0);
}

/// Wolves shake themselves dry. `swell` tells whether one is wet, `swell_dir` how far it is with shaking.
fn shake(e: &mut Entity, w: &mut World) {
    let walks = e.m().brain.mind.as_ref().is_some_and(|m| !m.ctl.idle());
    if e.m().swell != 0 && e.m().swell_dir == 0 && !walks && e.on_ground {
        e.m().swell_dir = 1;
        e.event(w, 8);
    }
    let step = e.m().swell_dir;
    if e.in_water() || e.in_rain(w) {
        e.m().swell = 1;
        if step > 0 {
            e.m().swell_dir = 0;
            e.event(w, 56);
        }
    } else if step > 0 {
        if step == 1 {
            let pitch = e.spread() * 0.2 + 1.0;
            e.sound(w, sound::ENTITY_WOLF_SHAKE, 0.4, pitch);
            w.notice_at(vs_data::ids::game_event::ENTITY_ACTION, e.pos, e, None);
        }
        // Two seconds, in the steps of Mojang's float.
        e.m().swell_dir += 1;
        if step == 42 {
            (e.m().swell, e.m().swell_dir) = (0, 0);
        }
    }
}

/// The rest of `aiStep`: what kinds of mobs do besides thinking and moving.
fn after(e: &mut Entity, w: &mut World) {
    use entity::*;
    match e.kind {
        WOLF => shake(e, w),
        HORSE | DONKEY | MULE | SKELETON_HORSE | ZOMBIE_HORSE | LLAMA | TRADER_LLAMA => horse(e, w),
        CAMEL | CAMEL_HUSK | NAUTILUS | ZOMBIE_NAUTILUS => dash(e, w),
        SHULKER => shulker::tick(e, w),
        SULFUR_CUBE => sulfur::gather(e, w),
        STRIDER => nether::stride(e, w, false),
        HAPPY_GHAST => glad::tick(e, w),
        ENDERMITE if !e.has_bit(bit::STAYS) && e.name.is_none() => {
            e.m().clock += 1;
            if e.m().clock >= 2400 {
                e.removed = true;
                return;
            }
        }
        _ => grudge::tick(e, w),
    }
    habits::after(e, w);
    if e.burns_in_sun() && in_sun(e, w) {
        if e.gear(Gear::Head).is_empty() {
            e.kindle(w, 160, "sun", None);
        } else if e.rng.next_int_bounded(2) > 0 {
            e.wear_down(w, Gear::Head, 1);
        }
    }
    if e.has_bit(bit::LOOTS) && w.env.rules.mob_griefing {
        pick_up(e, w);
    }
    let brain = &e.m().brain;
    let (animal, ages) = (brain.animal, brain.ageable);
    if ages {
        let m = e.m();
        let age = m.age;
        let fed = m.brain.fed;
        if fed > 0 {
            show_food(e, w, fed);
        }
        if age > 0 {
            e.m().age -= 1;
        } else if mob::can_grow(e) {
            mob::set_age(e, w, age + 1);
        }
        // However it came of age: by itself, or because it was fed.
        let m = e.m();
        let young = m.age < 0;
        if std::mem::replace(&mut m.brain.young, young) && !young {
            grown_up(e, w);
        }
    }
    if e.kind == TADPOLE && !e.has_bit(bit::AGE_LOCKED) && mob::tadpole_grows(e, w, 1) {
        return;
    }
    if e.m().brain.sealed > 0 {
        show_seal(e, w);
    }
    if animal {
        let m = e.m();
        if m.age != 0 {
            m.love = 0;
        }
        if m.love > 0 {
            m.love -= 1;
        }
    }
    if matches!(e.kind, BLAZE | ENDERMAN | STRIDER | SNOW_GOLEM) && (e.in_water() || e.in_rain(w)) {
        e.hurt(w, Harm::plain(damage::DROWN), 1.0);
    }
    match e.kind {
        PARROT if !e.on_ground && e.vel[1] < 0.0 => e.vel[1] *= 0.6,
        CHICKEN => {
            if !e.on_ground && e.vel[1] < 0.0 {
                e.vel[1] *= 0.6;
            }
            if e.m().age >= 0 && e.riders.is_empty() {
                if time_is_up(e, 6000) {
                    let egg = match data().entries("chicken_variant").get(e.m().look as usize).map(String::as_str) {
                        Some("cold") => item::BLUE_EGG,
                        Some("warm") => item::BROWN_EGG,
                        _ => item::EGG,
                    };
                    let pitch = e.spread() * 0.2 + 1.0;
                    e.sound(w, sound::ENTITY_CHICKEN_EGG, 1.0, pitch);
                    w.let_fall(e, e.pos, Stack::new(egg, 1));
                    w.notice_at(vs_data::ids::game_event::ENTITY_PLACE, e.pos, e, None);
                }
            }
        }
        ARMADILLO => {
            if time_is_up(e, 6000) && e.m().age >= 0 && w.env.rules.mob_drops {
                w.let_fall(e, e.pos, Stack::new(item::ARMADILLO_SCUTE, 1));
                let pitch = e.spread() * 0.2 + 1.0;
                e.sound(w, sound::ENTITY_ARMADILLO_SCUTE_DROP, 1.0, pitch);
                w.notice_at(vs_data::ids::game_event::ENTITY_PLACE, e.pos, e, None);
            }
        }
        SLIME | MAGMA_CUBE => {
            let fierce = e.m().size > 1 || e.kind == MAGMA_CUBE;
            if fierce {
                bump(e, w);
            }
        }
        SNOW_GOLEM => {
            let hot = w.climate(e.block()).temperature > 1.0;
            if hot {
                e.hurt(w, Harm::plain(damage::ON_FIRE), 1.0);
            }
            if w.griefing(e.block()) {
                for i in 0..4 {
                    let side = |a: i32| (a * 2 - 1) as f64 * 0.25;
                    let q = block_at([e.pos[0] + side(i % 2), e.pos[1], e.pos[2] + side(i / 2 % 2)]);
                    let snow = default_state(block::SNOW);
                    if w.get(q).is_air() && w.can_survive(snow, q) && w.may_change(e, q, snow) {
                        w.set_all(q, snow);
                        w.notice_by(vs_data::ids::game_event::BLOCK_PLACE, q, e);
                    }
                }
            }
        }
        IRON_GOLEM => {
            let y = e.pos[1] - 0.2;
            if flat2(e.vel) > 2.5e-7 && e.rng.next_int_bounded(5) == 0 && !w.get(block_at([e.pos[0], y, e.pos[2]])).is_air() {
                e.needs_sync |= false;
            }
        }
        COD | SALMON | PUFFERFISH | TROPICAL_FISH | TADPOLE if !e.in_water() && e.on_ground && e.hit_y => {
            let mut r = || ((e.rng.next_float() * 2.0 - 1.0) * 0.05) as f64;
            let (x, z) = (r(), r());
            e.vel = add(e.vel, [x, 0.4f32 as f64, z]);
            e.on_ground = false;
            e.needs_sync = true;
            let flop = match e.kind {
                COD => sound::ENTITY_COD_FLOP,
                SALMON => sound::ENTITY_SALMON_FLOP,
                PUFFERFISH => sound::ENTITY_PUFFER_FISH_FLOP,
                TADPOLE => sound::ENTITY_TADPOLE_FLOP,
                _ => sound::ENTITY_TROPICAL_FISH_FLOP,
            };
            let pitch = e.spread() * 0.2 + if e.is_baby() { 1.5 } else { 1.0 };
            let loud = e.info().volume;
            e.sound(w, flop, loud, pitch);
        }
        GUARDIAN | ELDER_GUARDIAN if !e.in_water() && e.on_ground => {
            let mut r = || ((e.rng.next_float() * 2.0 - 1.0) * 0.4) as f64;
            let (x, z) = (r(), r());
            e.vel = add(e.vel, [x, 0.5, z]);
            e.yaw = e.rng.next_float() * 360.0;
            e.on_ground = false;
            e.needs_sync = true;
        }
        ZOMBIE | HUSK | FROSTBITE | DROWNED | SKELETON => changes(e, w),
        VILLAGER => {
            // Shaking the head, or darkness.
            if e.m().clock > 0 {
                e.m().clock -= 1;
            }
        }
        ZOMBIE_VILLAGER => {
            if e.m().clock > 0 {
                e.m().clock -= 1;
                if e.m().clock == 0 {
                    cured(e, w);
                }
            }
        }
        WITHER => wither::tick(e, w),
        RAVAGER => crate::raid::tick_ravager(e, w),
        VEX => {
            e.flags.no_gravity = true;
            if e.m().clock > 0 {
                e.m().clock -= 1;
                if e.m().clock == 0 {
                    e.m().clock = 20;
                    e.hurt(w, Harm::plain(damage::STARVE), 1.0);
                }
            }
        }
        WANDERING_TRADER | TRADER_LLAMA => {
            own::swallow(e, w);
            e.removed |= own::leaves(e, w);
        }
        _ => {}
    }
    fish_dry_out(e, w);
}

/// It keeps looking where a command turned it for the rest of the tick.
pub fn hold_still(e: &mut Entity) {
    if let Some(m) = mob::of_mut(e).and_then(|m| m.brain.mind.as_mut()) {
        m.ctl.held = true;
    }
}

/// Whether it lives off its air on land, and needs none under water: `handleAirSupply`.
pub fn dries_out(kind: u16) -> bool {
    use entity::*;
    matches!(kind, COD | SALMON | PUFFERFISH | TROPICAL_FISH | SQUID | GLOW_SQUID | TADPOLE | AXOLOTL | NAUTILUS)
}

/// Water animals suffocate on land.
fn fish_dry_out(e: &mut Entity, w: &mut World) {
    use entity::*;
    if !dries_out(e.kind) || matches!(e.kind, AXOLOTL | NAUTILUS) && e.has_bit(bit::NO_AI) {
        return;
    }
    if e.in_water() || e.kind == AXOLOTL && e.in_rain(w) {
        let n = if e.kind == AXOLOTL { 6000 } else { e.most_air() };
        e.set_air(w, n);
        return;
    }
    e.set_air(w, e.air - 1);
    if e.air <= -20 {
        e.set_air(w, 0);
        let why = if matches!(e.kind, AXOLOTL | NAUTILUS) { damage::DRY_OUT } else { damage::DROWN };
        e.hurt(w, Harm::plain(why), 2.0);
    }
}

/// Slimes hurt whom they touch.
fn bump(e: &mut Entity, w: &mut World) {
    let id = e.id;
    let near = w.entities.find(&e.aabb(), |o| o.id != id && !o.is_dead() && (o.player().is_some_and(|p| !p.mode.invulnerable()) || o.kind == entity::IRON_GOLEM) && !w.spares(e, o));
    let n = e.attr(attr::ATTACK_DAMAGE) as f32 + if e.kind == entity::MAGMA_CUBE { 2.0 } else { 0.0 };
    for t in near {
        let by = Harm::from(damage::MOB_ATTACK, e);
        let struck = w.with_entity(t, |w, t| {
            w.strikes(e, t);
            w.lending(e, |w| t.hurt(w, by, n))
        });
        if struck == Some(true) {
            let pitch = e.spread() * 0.2 + 1.0;
            e.sound(w, sound::ENTITY_SLIME_ATTACK, 1.0, pitch);
        }
    }
}

/// Zombies under water turn into drowned, and in powder snow into frostbites. Skeletons turn into strays there.
fn changes(e: &mut Entity, w: &mut World) {
    use entity::*;
    // What it turns into, and with which sound.
    let wet = match e.kind {
        ZOMBIE => Some((DROWNED, 1040)),
        HUSK => Some((ZOMBIE, 1041)),
        FROSTBITE => Some((ZOMBIE, 1057)),
        _ => None,
    };
    let cold = match e.kind {
        ZOMBIE => Some((FROSTBITE, 1056)),
        HUSK => Some((ZOMBIE, 1041)),
        DROWNED => Some((ZOMBIE, 1058)),
        SKELETON => Some((STRAY, 1048)),
        _ => None,
    };
    if e.is_dead() || e.has_bit(bit::NO_AI) {
        return;
    }
    let (soaks, chills) = (e.water.eyes, e.in_powder_snow && !e.dressed_warmly());
    let m = e.m();
    let count = |n: &mut i32, on: bool, start: i32| {
        *n = if on { *n + 1 } else { 0 };
        *n > start + mob::CHANGING
    };
    let mut to = wet.filter(|_| count(&mut m.clock, soaks, mob::SOAKED));
    if to.is_none() {
        to = cold.filter(|_| count(&mut m.chill, chills, mob::CHILLED));
    }
    let Some((kind, sound)) = to else { return };
    let (silent, at, bold) = (e.flags.silent, e.block(), e.has_bit(bit::BREAKS_DOORS));
    let id = mob::turn_into(e, w, kind);
    if kind != STRAY {
        w.with_entity(id, |w, z| {
            let n = mob::special(w);
            mob::strengthen(z, w, n);
            if bold {
                z.m().mark(bit::BREAKS_DOORS, true);
            }
        });
    }
    if !silent {
        w.level_event(None, sound, at, 0);
    }
}

fn cured(e: &mut Entity, w: &mut World) {
    if let Some(p) = e.m().owner.and_then(|o| w.entities.by_uuid(o)) {
        w.feat(p, Feat::Cured);
    }
    let mut trade = e.m().trade.take();
    if let (Some(t), Some(by)) = (&mut trade, e.m().owner) {
        t.remember(by, super::trade::Rumour::MajorPositive, 20);
        t.remember(by, super::trade::Rumour::MinorPositive, 25);
    }
    let id = mob::turn_into(e, w, entity::VILLAGER);
    w.level_event(None, 1027, e.block(), 0);
    if let Some(v) = w.entities.get_mut(id) {
        v.m().trade = trade;
        v.m().owner = None;
    }
    w.with_entity(id, |w, v| crate::rare::because("conversion", || v.add_effect(w, effect::NAUSEA, 200, 0)));
}

/// Mobs that collect things take what lies around them.
fn pick_up(e: &mut Entity, w: &mut World) {
    if e.is_dead() {
        return;
    }
    let near = w.entities.find(&inflate(e.aabb(), [1.0, 0.0, 1.0]), |o| matches!(&o.body, Body::Item(i) if i.delay == 0));
    for id in near {
        let Some(Body::Item(i)) = w.entities.get(id).map(|o| &o.body) else { continue };
        let (it, from) = (i.stack.clone(), i.thrower);
        if it.is_empty() || !wants_item(e, w, &it) {
            continue;
        }
        let n = if e.kind != entity::PIGLIN {
            equip(e, w, &it)
        } else if it.is(item::GOLD_NUGGET) {
            it.count
        } else {
            1
        };
        if n == 0 {
            continue;
        }
        e.tell_all(w, crate::player::take_packet(id, e.id, n));
        if let Some(p) = from.and_then(|u| w.entities.by_uuid(u)) {
            w.feat(p, Feat::Gave(Snap::of(e), it.item));
        }
        let empty = w.entities.get_mut(id).is_some_and(|o| match &mut o.body {
            Body::Item(i) => {
                i.stack.shrink(n);
                i.stack.is_empty()
            }
            _ => false,
        });
        if empty {
            w.remove_entity(id);
        }
        if e.kind == entity::PIGLIN {
            nether::picked(e, w, it.with_count(n));
        }
    }
}

/// `canHoldItem`.
fn may_hold(e: &Entity, s: &Stack) -> bool {
    use entity::*;
    match e.kind {
        ZOMBIE | HUSK | DROWNED | FROSTBITE | ZOMBIE_VILLAGER | ZOMBIFIED_PIGLIN => !(s.tag(ItemTag::Eggs) && e.is_baby() && e.vehicle.is_some()),
        WITHER_SKELETON => !s.tag(ItemTag::WitherSkeletonDislikedWeapons),
        _ => true,
    }
}

/// `wantsToPickUp`.
fn wants_item(e: &Entity, w: &World, s: &Stack) -> bool {
    use entity::*;
    let not = match e.kind {
        PIGLIN => return nether::wants(e, w, s),
        PIGLIN_BRUTE => !s.is(item::GOLDEN_AXE),
        SKELETON | STRAY | BOGGED | PARCHED | WITHER_SKELETON => s.tag(ItemTag::Spears),
        DROWNED => s.tag(ItemTag::Spears) || s.is(item::GLOW_INK_SAC),
        ZOMBIE | HUSK | FROSTBITE | ZOMBIE_VILLAGER => s.is(item::GLOW_INK_SAC),
        _ => false,
    };
    !not && may_hold(e, s)
}

/// `getPreferredWeaponType`.
fn favourite(e: &Entity) -> Option<ItemTag> {
    use entity::*;
    Some(match e.kind {
        FROSTBITE => ItemTag::FrostbitePreferredWeapons,
        SKELETON | STRAY | BOGGED | PARCHED => ItemTag::SkeletonPreferredWeapons,
        DROWNED => ItemTag::DrownedPreferredWeapons,
        PILLAGER => ItemTag::PillagerPreferredWeapons,
        PIGLIN if !e.is_baby() => ItemTag::PiglinPreferredWeapons,
        _ => return None,
    })
}

/// `canReplaceCurrentItem`: whether something new is worth swapping `old` for.
fn better(e: &Entity, new: &Stack, old: &Stack, g: Gear) -> bool {
    let likes = |s: &Stack| favourite(e).is_some_and(|t| s.tag(t));
    let cursed = |s: &Stack| s.enchantment_named("binding_curse") > 0;
    match e.kind {
        entity::PIGLIN => {
            if cursed(old) {
                return false;
            }
            let (a, b) = (nether::loved(new) || likes(new), nether::loved(old) || likes(old));
            if a != b {
                return a;
            }
        }
        entity::DROWNED if old.is(item::NAUTILUS_SHELL) => return false,
        _ => {}
    }
    if old.is_empty() {
        return true;
    }
    let worth = |s: &Stack, a: u8| -> f64 { s.info().modifiers.iter().filter(|m| m.attribute == a && m.operation == 0 && g.in_group(&m.slot)).map(|m| m.amount).sum() };
    let kinds = if Gear::ARMOR.contains(&g) {
        if cursed(old) {
            return false;
        }
        [attr::ARMOR, attr::ARMOR_TOUGHNESS]
    } else if g == Gear::Hand {
        if likes(new) != likes(old) {
            return likes(new);
        }
        [attr::ATTACK_DAMAGE; 2]
    } else {
        return false;
    };
    for a in kinds {
        let (x, y) = (worth(new, a), worth(old, a));
        if x != y {
            return x > y;
        }
    }
    let (x, y) = (new.enchantments().len(), old.enchantments().len());
    if x != y {
        x > y
    } else if new.damage() != old.damage() {
        new.damage() < old.damage()
    } else {
        new.custom_name().is_some() && old.custom_name().is_none()
    }
}

/// `equipItemIfPossible`. Returns how many it took.
fn equip(e: &mut Entity, w: &mut World, s: &Stack) -> i32 {
    let mut g = crate::menu::gear_of(s).unwrap_or(Gear::Hand);
    if s.is_empty() || matches!(g, Gear::Body | Gear::Saddle) {
        return 0;
    }
    let mut fits = better(e, s, e.gear(g), g);
    if Gear::ARMOR.contains(&g) && !fits {
        g = Gear::Hand;
        fits = e.gear(g).is_empty();
    }
    if !fits || !may_hold(e, s) {
        return 0;
    }
    let old = e.gear_mut(g).map(Stack::take).unwrap_or(Stack::EMPTY);
    if !old.is_empty() && (e.rng.next_float() - 0.1).max(0.0) < e.m().drops[g as usize] {
        w.let_fall(e, e.pos, old);
    }
    let n = if Gear::ARMOR.contains(&g) { 1 } else { s.count };
    if let Some(x) = e.gear_mut(g) {
        *x = s.with_count(n);
    }
    let m = e.m();
    m.drops[g as usize] = 2.0;
    m.mark(bit::STAYS, true);
    n
}

/// `TamableAnimal.tryToTeleportToOwner`: appears next to its owner.
fn catch_up(e: &mut Entity, w: &mut World, owner: i32) -> bool {
    let Some(at) = w.entities.get(owner).map(Entity::block) else { return false };
    for _ in 0..10 {
        let (x, z) = (e.rng.next_int_bounded(7) - 3, e.rng.next_int_bounded(7) - 3);
        if x.abs() < 2 && z.abs() < 2 {
            continue;
        }
        let q = at.add(x, e.rng.next_int_bounded(3) - 1, z);
        let flies = e.kind == entity::PARROT;
        if path::way_at(&*w, q.x, q.y, q.z) != Way::Walkable || !flies && w.get(q.rel(Dir::Down)).block_info().leaves {
            continue;
        }
        let to = [q.x as f64 + 0.5, q.y as f64, q.z as f64 + 0.5];
        if w.is_free(&e.aabb_at(to), Mover3::of(e), e.id) {
            let Some(to) = rare::hop(e, w, to) else { return false };
            e.pos = to;
            e.needs_sync = true;
            e.fall = 0.0;
            return true;
        }
    }
    false
}
