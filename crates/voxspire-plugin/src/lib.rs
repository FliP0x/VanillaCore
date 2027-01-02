//! Plugins for Voxspire.
//!
//! A plugin is one WebAssembly file. The server calls it when something happens that it listens to, or when somebody
//! types one of its commands. Three things are worth knowing:
//!
//! * **All or nothing.** What a plugin changes only counts once its function has returned. If it crashes, returns an
//!   error or takes too long, nothing has happened: no item is lost and none is there twice.
//! * **Nothing stays in memory.** Every call starts with the memory as it was in the beginning. What has to last is
//!   kept with `player.set(..)` or `server().set(..)`, and is saved together with the world.
//! * **No threads to think about.** The server runs plugins on several cores by itself. Data of a player goes along
//!   with the player; data of the whole server changes for everybody at once.

pub mod wire;
use wire::{Pack, Unpack, Wire, messages};

/// Goes up when plugins made before would not work any more.
pub const VERSION: i32 = 1;

/// Things that happen. The first ones are questions: a plugin may refuse them, and change what is noted there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum On {
    /// Somebody wants to break a block.
    Break,
    /// Somebody wants to place a block. `block` is where, `item` what they hold.
    Place,
    /// Somebody clicks a block.
    Use,
    /// Somebody uses what they hold, without a block.
    UseItem,
    /// Somebody clicks the entity `target`.
    UseEntity,
    /// Something is about to be hurt. `number` is how much, before armour, and may be changed.
    Hurt,
    /// Somebody throws an item away.
    Drop,
    /// Somebody is about to pick up an item.
    PickUp,
    /// Somebody finishes eating or drinking.
    Eat,
    /// Somebody opens a chest, a furnace or another screen. `screen` is which.
    Open,
    /// Somebody writes to everybody. `text` may be changed.
    Chat,
    /// Somebody types a command. `text` is all of it, without the slash, and may be changed.
    Command,
    /// Somebody has written on a sign. `text` has a line for each of the sign, and may be changed.
    Sign,
    /// Somebody lies down to sleep.
    Sleep,
    /// Somebody gets experience. `number` may be changed.
    Experience,
    /// Somebody wants to join. They are not in the world yet, so nothing can be asked about them.
    Enter,
    /// A mob appears by itself.
    Spawn,
    /// Somebody throws or shoots something. `item` is what.
    Shoot,
    /// Something blows up. If refused, blocks stay whole. `number` is the power.
    Explode,
    /// A piston at `block` moves.
    Piston,
    /// Water or lava flows to `block`.
    Flow,
    /// Fire spreads to `block`, or destroys it.
    Burn,
    /// Somebody is about to be somewhere else, by a command, a portal or a pearl. `to` may be changed, `text` is why.
    Teleport,
    /// Somebody clicks in a screen. `screen` is which, `number` the slot (-1 outside), `item` what is in it, `text` how:
    /// left, right, shift left, shift right, key 1 to 9, key f, middle, drop, drop all, drag, double. In a menu of a
    /// plugin nothing can be taken or put, so there is nothing to refuse.
    Click,
    /// Somebody changes the game mode (`text` is the new one) or starts to fly (`fly`) or stops (`land`).
    Mode,
    /// A command is typed into the console. `text` may be changed.
    ServerCommand,
    /// Somebody types a command that has a word of the kind `choice`. `text` is all of it so far, without the slash,
    /// and `list` what may come next: add to it.
    Complete,
    /// A dispenser or dropper at `block` uses `item`.
    Dispense,
    /// A block was broken.
    Broke,
    /// A block was placed.
    Placed,
    /// A player died.
    Died,
    /// Something else that lives died.
    Killed,
    Joined,
    Left,
    Respawned,
    /// Somebody came to another dimension. `text` is the one they left.
    Travelled,
    /// Somebody made an advancement. `text` is its name.
    Advancement,
    /// Somebody holds another slot. `number` is which.
    Held,
    /// Somebody begins to sneak (`number` is 1) or stops.
    Sneak,
    /// Somebody walked to another block. `to` is where.
    Moved,
    /// Somebody closed a screen. `screen` is which.
    Closed,
    Started,
    Stopping,
    Second,
    Minute,
    /// The time set with `after` is over. `text` is its name.
    Timer,
    /// A mod or other program of somebody says something. `text` is the channel, `data` what it says.
    Message,
    /// Somebody hits a block to break it, or in the creative mode to break it at once. May be refused.
    Dig,
    /// Somebody hits the air.
    Swing,
    /// Somebody puts what is in their hands into the other one. May be refused.
    Swap,
    /// Somebody's hunger changes to `number`. May be refused.
    Hunger,
    /// Somebody's game tells about itself. `text` is what, `list` more about it: `settings` with the language,
    /// `loaded` when they see the world, `pack` with how a resource pack went, `click` with the name of a button.
    Client,
    /// Something is about to die, and `target` stays alive if this is refused. `text` is what everybody will read, `number` the experience,
    /// `screen` how it dies, and `data` what it leaves. All may be changed; in `list`, `keep items` and `keep level` are for players,
    /// and `other drops` says that `data` has been changed.
    Dying,
    /// `target` gets `number` of its health back, which may be changed. `text` is why: `food`, `peaceful`, `effect` or `potion`.
    Heal,
    /// The weather turns. `text` is the new one: `clear`, `rain` or `thunder`.
    Weather,
    /// Somebody fishes. `text` is what happens: `cast`, `bite`, `fish` with the `item`, `entity` with the `target`, `ground` or `nothing`.
    /// `by` is the bobber.
    Fish,
    /// A block changes without a player. `block` is the old one, `screen` the new one, `target` the mob or falling block that does it, or nobody
    /// if it happens by itself: something grows, melts, spreads or falls off.
    Change,
    /// The mob `target` is about to go for `by`.
    Target,
    /// `target` catches fire, for `number` ticks. `text` is why: `sun`, `fire`, `lava`, `lightning` or `attack` by `by`.
    Ignite,
    /// The arrow, potion or other thing `target` hits `by`, or `block` on the side `text`. If refused, it flies on.
    Hit,
    /// Somebody is about to be thrown out. `text` is why, and may be changed.
    Kick,
    /// The commands somebody gets to see are in `list`. Take out what they should not see.
    Names,
    /// Somebody shears `target`.
    Shear,
    /// The animal `target` has young with `by`.
    Breed,
    /// `target` sits down on `by` (`text` is `on`) or gets off (`off`).
    Ride,
    /// The redstone dust at `block` is about to have the strength `number`, which may be changed. `text` is the old one.
    Power,
    /// A hopper moves `item` from `block` to `to`.
    Carry,
    /// Something is about to blow up. `number` is the power, and may be changed.
    Prime,
    /// Somebody has written a book. `list` has the pages and `text` the title, if it is signed. Both may be changed.
    Book,
    /// A totem saves `target`.
    Saved,
    /// A Nether portal is about to be lit at `block`.
    Portal,
    /// Somebody tames `target`.
    Tame,
    /// Somebody stops breaking the `block`.
    LetGo,
    /// A piece of the world comes (`number` is 1) or goes. `to` is in it.
    Chunk,
    /// Everything that few plugins wait for. `text` is what, like `break item` or `lightning`. Most of it may be refused.
    /// What happens while `player` is not in the world is left out.
    Other,
}

impl On {
    pub const ALL: [On; 75] = {
        use On::*;
        [
            Break, Place, Use, UseItem, UseEntity, Hurt, Drop, PickUp, Eat, Open, Chat, Command, Sign, Sleep, Experience, Enter, Spawn, Shoot, Explode, Piston, Flow, Burn, Teleport, Click, Mode, ServerCommand, Complete, Dispense, Broke, Placed, Died, Killed,
            Joined, Left, Respawned, Travelled, Advancement, Held, Sneak, Moved, Closed, Started, Stopping, Second, Minute, Timer, Message, Dig, Swing, Swap, Hunger, Client, Dying,
            Heal, Weather, Fish, Change, Target, Ignite, Hit, Kick, Names, Shear, Breed, Ride, Power, Carry, Prime, Book, Saved, Portal, Tame, LetGo, Chunk, Other,
        ]
    };

    /// Whether plugins may refuse it.
    pub fn asks(self) -> bool {
        self as u8 <= On::Dispense as u8 || matches!(self, On::Dig | On::Swap | On::Hunger | On::Other) || (On::Dying as u8..=On::Tame as u8).contains(&(self as u8))
    }
}

impl Usage {
    /// The name of the command, without what follows it.
    pub fn name(&self) -> &str {
        self.line.split(' ').next().unwrap_or_default().trim_end_matches('*')
    }
}

/// The events a plugin listens to.
pub fn on(list: &[On]) -> Vec<u8> {
    list.iter().map(|o| *o as u8).collect()
}

messages! {
    /// Somebody who is on the server.
    pub struct Player { pub id: u128, pub name: String, pub operator: bool }
    /// A place to stand.
    pub struct Spot { pub world: String, pub x: f64, pub y: f64, pub z: f64, pub yaw: f64, pub pitch: f64 }
    pub struct Block { pub world: String, pub x: i32, pub y: i32, pub z: i32, pub name: String }
    /// Some items of one kind. `data` is everything about them, names and enchantments too.
    pub struct Item { pub name: String, pub count: i32, pub data: Vec<u8> }

    /// Something in the world. `name` is empty unless it is a player.
    pub struct Being { pub id: u128, pub kind: String, pub name: String }
    /// Only what belongs to an event is filled in. `player` is whoever does it, or whom it happens to; `target` is
    /// the entity it happens to, and `by` who is behind that.
    pub struct Event { pub on: u8, pub player: Option<Player>, pub target: Option<Being>, pub by: Option<Being>, pub block: Option<Block>, pub item: Option<Item>, pub to: Option<Spot>, pub text: String, pub number: f64, pub screen: String, pub list: Vec<String>, pub data: Vec<u8> }
    /// Somebody on a list.
    pub struct Listed { pub who: Player, pub text: String, pub number: f64 }
    /// A screen like a chest, of 1 to 6 rows. What is in it can only be clicked, which comes back as `On::Click` with
    /// `name` as its `screen`. Showing one with the same name and rows again only changes what is in it.
    pub struct Menu { pub name: String, pub title: String, pub rows: i32, pub items: Vec<Option<Item>> }
    /// What a plugin gives back: the text for a command, or an event it has changed.
    pub struct Answer { pub text: String, pub event: Option<Event> }
    pub struct Command { pub by: Option<Player>, pub name: String, pub rest: String }
    /// How a command is written, like `warp name:word`, or `warp name:choice` to help with `On::Complete`, what it is for, and whether everybody may use it.
    pub struct Usage { pub line: String, pub help: String, pub everybody: bool }
    pub struct About { pub name: String, pub version: String, pub text: String, pub on: Vec<u8>, pub commands: Vec<Usage> }

    /// A box of blocks, with both corners. `to_x` below `x` stands for everything there is of the world.
    pub struct Area { pub world: String, pub x: i32, pub y: i32, pub z: i32, pub to_x: i32, pub to_y: i32, pub to_z: i32 }
    /// The blocks of an area. `cells` has two bytes for each, x first, then z, then y: its place among the `names`,
    /// which are like `oak_stairs[facing=east]`.
    pub struct Blocks { pub names: Vec<String>, pub cells: Vec<u8> }
    pub struct Found { pub being: Being, pub at: Spot }
    pub struct Done { pub well: bool, pub text: String }

    /// Something that can be looked at.
    pub enum What {
        /// A player, an animal or anything else that moves.
        Being(u128),
        /// The ender chest of a player.
        Ender(u128),
        /// The menu that somebody has open.
        Screen(u128),
        /// What somebody holds with the mouse.
        Cursor(u128),
        Block(String, i32, i32, i32),
        World(String)
    }
    pub enum Owner { Server, Player(u128) }
    pub enum Call { Event(Event), Command(Command) }
    /// What plugins ask of the server.
    pub enum Ask {
        Get(Owner, String),
        Set(Owner, String, Option<Vec<u8>>),
        /// All names that begin like this.
        Names(Owner, String),
        Online,
        Spot(u128),
        /// What somebody holds.
        Held(u128),
        /// Takes so many of what somebody holds.
        TakeHeld(u128, i32),
        /// Gives the whole stack or nothing.
        Give(u128, Vec<u8>),
        Tell(u128, String),
        Announce(String),
        /// Takes somebody somewhere: at once, or with the server's waiting time.
        Send(u128, Spot, String, bool),
        /// A line above the hotbar.
        Hint(u128, String),
        /// Has the server do a command once the call is over.
        Run(String),
        /// Calls the plugin again after so many ticks, about a player or not.
        After(i32, Option<u128>, String),
        BlockAt(String, i32, i32, i32),
        /// How many of an item somebody carries.
        Count(u128, String),
        /// Takes so many of an item, or none if there are not enough.
        Take(u128, String, i32),
        /// Some of an item, written like in `/give`.
        Make(String, i32),
        Menu(u128, Menu),
        Close(u128),
        /// Says something to a mod or other program of somebody.
        Packet(u128, String, Vec<u8>),
        /// Everything about something, as binary tags without a name. Nothing if it is not there, or not loaded.
        See(What),
        /// Nothing if a part of it is not loaded.
        Blocks(Area),
        /// All that moves in there.
        Beings(Area),
        /// What is in it: a player's bag (36 places, then feet, legs, chest, head, other hand), a chest, or what a mob
        /// wears (hand, other hand, feet, legs, chest, head).
        Items(What),
        /// Everybody who has ever been here.
        Known,

        // The rest is only for plugins made for Paper. They change things at once, and nothing is taken back.
        /// Does a command for somebody or the console, and says what came of it. Quietly if nobody shall hear of it.
        Do(Option<u128>, String, bool),
        /// Changes something, by the same tags as `See`.
        Change(What, Vec<u8>),
        /// Places the block, whose name may have more about it, with or without its neighbours noticing.
        Put(Block, bool),
        SetItem(What, i32, Option<Item>),
        Spawn(String, Spot, Vec<u8>),
        /// Sends somebody a packet of the game as it is.
        Show(u128, Vec<u8>),
        /// Shows a chest that things can be taken from and put in.
        Chest(u128, Menu),
        /// The commands and the events of this plugin, from now on.
        Learn(Vec<Usage>),
        Hear(Vec<u8>),
        /// Whether a part of the world has ever been made, loaded or not.
        Have(String, i32, i32),
        /// Keeps a part of the world loaded, or no longer.
        Hold(String, i32, i32, bool),
        /// What is counted for a player, like `mined` and `stone`, and what it shall be, if anything.
        Stat(u128, String, String, bool, i32),
        /// Opens a written book.
        Read(u128, Option<Item>),
        /// Opens the screen of a block for somebody.
        Look(u128, String, i32, i32, i32),
        /// `operators`, `whitelist`, `banned` or `known`: who, with a text and a number that belong to it.
        People(String),
        /// Whatever is rarely asked, by its name: facts, recipes, what a block drops. With binary tags both ways.
        More(String, Vec<u8>)
    }
}

#[cfg(target_arch = "wasm32")]
mod inside;
#[cfg(target_arch = "wasm32")]
pub use inside::*;
