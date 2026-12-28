//! Java hash codes and `java.util.HashSet` iteration order.
//!
//! Redstone dust updates its neighbors in `HashSet` order, so contraptions depend on it.

pub trait JavaHash {
    fn java_hash(&self) -> i32;
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
}

impl JavaHash for BlockPos {
    fn java_hash(&self) -> i32 {
        self.y
            .wrapping_add(self.z.wrapping_mul(31))
            .wrapping_mul(31)
            .wrapping_add(self.x)
    }
}

/// `String.hashCode()`, which works on UTF-16 units.
pub fn java_string_hash(s: &str) -> i32 {
    s.encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
}

/// A set that iterates in the order of a Java `HashSet`.
///
/// A crowded bucket makes a small Java table grow early. In a large one the bucket becomes a red-black tree. That
/// tree still keeps a list of its elements, but moves its root to the front, so the tree has to be followed as well.
/// Two elements of the same hash end up in such a tree by their memory address; no order can be right for them.
pub struct JavaHashSet<T> {
    buckets: Vec<Bucket<T>>,
    len: usize,
    /// All buckets before this one are empty.
    first: usize,
}

struct Bucket<T> {
    list: Vec<T>,
    tree: Option<Box<Tree>>,
}

impl<T> Bucket<T> {
    const EMPTY: Self = Self { list: Vec::new(), tree: None };
}

fn spread(value: &impl JavaHash) -> u32 {
    let h = value.java_hash() as u32;
    h ^ h >> 16
}

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Node {
    hash: i32,
    red: bool,
    up: u32,
    /// Smaller and larger hashes.
    down: [u32; 2],
}

/// The tree of a crowded bucket. Its nodes have the numbers of the list `order`, which runs beside the elements.
struct Tree {
    nodes: Vec<Node>,
    root: u32,
    order: Vec<u32>,
}

impl Tree {
    /// Builds the tree of a list. Also returns which element has moved to the front.
    fn new(hashes: impl Iterator<Item = u32>) -> (Self, usize) {
        let mut t = Self { nodes: Vec::new(), root: NONE, order: Vec::new() };
        for h in hashes {
            t.add(h as i32);
            t.order.push(t.order.len() as u32);
        }
        let front = t.front();
        (t, front)
    }

    /// Moves the root to the front of the list and tells where it was.
    fn front(&mut self) -> usize {
        let at = self.order.iter().position(|n| *n == self.root).expect("the root is one of the nodes");
        self.order[..=at].rotate_right(1);
        at
    }

    /// Adds a node and returns the one above it as it is put in.
    fn add(&mut self, hash: i32) -> u32 {
        let new = self.nodes.len() as u32;
        let (mut p, mut up, mut side) = (self.root, NONE, 0);
        while p != NONE {
            up = p;
            side = (self.nodes[p as usize].hash < hash) as usize;
            p = self.nodes[p as usize].down[side];
        }
        self.nodes.push(Node { hash, red: true, up, down: [NONE; 2] });
        if up == NONE {
            self.root = new;
        } else {
            self.nodes[up as usize].down[side] = new;
        }
        self.balance(new);
        up
    }

    fn at(&mut self, n: u32) -> &mut Node {
        &mut self.nodes[n as usize]
    }

    fn is_red(&self, n: u32) -> bool {
        n != NONE && self.nodes[n as usize].red
    }

    fn balance(&mut self, mut x: u32) {
        loop {
            let up = self.at(x).up;
            if !self.is_red(up) {
                break;
            }
            // The root is black, so there is a node above a red one.
            let top = self.at(up).up;
            let side = (self.at(top).down[1] == up) as usize;
            let other = self.at(top).down[1 - side];
            if self.is_red(other) {
                self.at(other).red = false;
                self.at(up).red = false;
                self.at(top).red = true;
                x = top;
                continue;
            }
            if self.at(up).down[1 - side] == x {
                x = up;
                self.turn(x, side);
            }
            let up = self.at(x).up;
            self.at(up).red = false;
            self.at(top).red = true;
            self.turn(top, 1 - side);
        }
        let root = self.root;
        self.at(root).red = false;
    }

    /// Lets the node on the other side take the place of `p`, which goes down to `side`.
    fn turn(&mut self, p: u32, side: usize) {
        let r = self.at(p).down[1 - side];
        let inner = self.at(r).down[side];
        self.at(p).down[1 - side] = inner;
        if inner != NONE {
            self.at(inner).up = p;
        }
        let up = self.at(p).up;
        self.at(r).up = up;
        if up == NONE {
            self.root = r;
        } else {
            let from = (self.at(up).down[1] == p) as usize;
            self.at(up).down[from] = r;
        }
        self.at(r).down[side] = p;
        self.at(p).up = r;
    }
}

impl<T: JavaHash + Eq> Default for JavaHashSet<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: JavaHash + Eq> JavaHashSet<T> {
    pub fn new() -> Self {
        Self { buckets: std::iter::repeat_with(|| Bucket::EMPTY).take(16).collect(), len: 0, first: 0 }
    }

    fn index(value: &T, capacity: usize) -> usize {
        spread(value) as usize & (capacity - 1)
    }

    /// Returns false if the value was already present.
    pub fn insert(&mut self, value: T) -> bool {
        let capacity = self.buckets.len();
        let i = Self::index(&value, capacity);
        let b = &mut self.buckets[i];
        if b.list.contains(&value) {
            return false;
        }
        if let Some(t) = &mut b.tree {
            let new = t.nodes.len() as u32;
            let up = t.add(spread(&value) as i32);
            let at = t.order.iter().position(|n| *n == up).map_or(0, |i| i + 1);
            t.order.insert(at, new);
            b.list.insert(at, value);
            let from = t.front();
            b.list[..=from].rotate_right(1);
        } else {
            b.list.push(value);
            if b.list.len() > 8 {
                if capacity < 64 {
                    self.grow();
                } else {
                    Self::plant(b);
                }
            }
        }
        self.len += 1;
        self.first = self.first.min(i);
        if self.len > self.buckets.len() / 4 * 3 {
            self.grow();
        }
        true
    }

    fn plant(b: &mut Bucket<T>) {
        let (t, from) = Tree::new(b.list.iter().map(spread));
        b.list[..=from].rotate_right(1);
        b.tree = Some(Box::new(t));
    }

    /// Taking something out of a crowded bucket forgets its tree.
    pub fn remove(&mut self, value: &T) -> bool {
        let i = Self::index(value, self.buckets.len());
        let b = &mut self.buckets[i];
        let Some(at) = b.list.iter().position(|v| v == value) else { return false };
        b.list.remove(at);
        b.tree = None;
        self.len -= 1;
        true
    }

    /// Takes out the element an iterator would give first.
    pub fn pop_first(&mut self) -> Option<T> {
        while let Some(b) = self.buckets.get_mut(self.first) {
            if !b.list.is_empty() {
                self.len -= 1;
                b.tree = None;
                return Some(b.list.remove(0));
            }
            self.first += 1;
        }
        self.first = 0;
        None
    }

    fn grow(&mut self) {
        self.first = 0;
        let old = self.buckets.len();
        self.buckets.resize_with(old * 2, || Bucket::EMPTY);
        for i in 0..old {
            let was = std::mem::replace(&mut self.buckets[i], Bucket::EMPTY);
            let all = was.list.len();
            for value in was.list {
                let to = Self::index(&value, old * 2);
                self.buckets[to].list.push(value);
            }
            let Some(t) = was.tree else { continue };
            // If everything stays together, so does the tree.
            if let Some(i) = [i, i + old].into_iter().find(|i| self.buckets[*i].list.len() == all) {
                self.buckets[i].tree = (all > 6).then_some(t);
                continue;
            }
            for i in [i, i + old] {
                if self.buckets[i].list.len() > 6 {
                    Self::plant(&mut self.buckets[i]);
                }
            }
        }
    }

    pub fn contains(&self, value: &T) -> bool {
        self.buckets[Self::index(value, self.buckets.len())].list.contains(value)
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.buckets.iter().flat_map(|b| &b.list)
    }
}
