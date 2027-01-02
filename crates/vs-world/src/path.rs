//! Ways into data, such as `Items[{id:"minecraft:stick"}].components."minecraft:damage"`.

use vs_net::nbt::{Compound, Nbt};

#[derive(Clone, Debug)]
enum Step {
    Name(String),
    /// By name, and only if it holds these.
    Fitting(String, Nbt),
    /// The whole, if it holds these. Only at the beginning.
    Root(Nbt),
    At(i32),
    All,
    /// Those of a list that hold these.
    Like(Nbt),
}

#[derive(Clone, Debug)]
pub struct Path(Vec<Step>);

/// Whether everything in `want` is in `has`, too.
pub fn holds(has: &Nbt, want: &Nbt) -> bool {
    match (want, has) {
        (Nbt::Compound(w), Nbt::Compound(h)) => w.entries().all(|(k, v)| h.get(k).is_some_and(|h| holds(h, v))),
        (Nbt::List(w), Nbt::List(h)) => if w.is_empty() { h.is_empty() } else { w.iter().all(|v| h.iter().any(|h| holds(h, v))) },
        _ => same(has, want),
    }
}

/// Equal, in whatever order things are written down.
pub fn same(a: &Nbt, b: &Nbt) -> bool {
    match (a, b) {
        (Nbt::Compound(a), Nbt::Compound(b)) => a.0.len() == b.0.len() && a.entries().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w))),
        (Nbt::List(a), Nbt::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        _ => a == b,
    }
}

/// How many things are in a list of any kind.
fn len(n: &Nbt) -> Option<usize> {
    match n {
        Nbt::List(l) => Some(l.len()),
        Nbt::ByteArray(l) => Some(l.len()),
        Nbt::IntArray(l) => Some(l.len()),
        Nbt::LongArray(l) => Some(l.len()),
        _ => None,
    }
}

/// Turns lists of numbers into plain ones for as long as something is done to them, and back.
fn as_list<R>(n: &mut Nbt, f: impl FnOnce(&mut Vec<Nbt>) -> R) -> Option<R> {
    let mut l: Vec<Nbt> = match n {
        Nbt::List(l) => return Some(f(l)),
        Nbt::ByteArray(l) => l.iter().map(|v| Nbt::Byte(*v as i8)).collect(),
        Nbt::IntArray(l) => l.iter().map(|v| Nbt::Int(*v)).collect(),
        Nbt::LongArray(l) => l.iter().map(|v| Nbt::Long(*v)).collect(),
        _ => return None,
    };
    let r = f(&mut l);
    let ints = l.iter().filter_map(Nbt::as_int);
    match n {
        Nbt::ByteArray(o) => *o = ints.map(|v| v as _).collect(),
        Nbt::IntArray(o) => *o = ints.map(|v| v as _).collect(),
        Nbt::LongArray(o) => *o = ints.collect(),
        _ => {}
    }
    Some(r)
}

fn index(i: i32, len: usize) -> Option<usize> {
    usize::try_from(if i < 0 { len as i32 + i } else { i }).ok().filter(|i| *i < len)
}

impl Path {
    /// Reads a path up to the next space, and gives back what comes after it.
    pub fn read(text: &str) -> Result<(Self, &str), String> {
        let mut rest = text.trim_start();
        let bad = |r: &str| format!("Not a path: {}", &text[..(text.len() - r.len()).max(text.len().min(1))]);
        let mut steps = Vec::new();
        loop {
            let Some(c) = rest.chars().next() else { return Err(bad(rest)) };
            match c {
                '[' if rest[1..].starts_with('{') => {
                    let (n, r) = crate::snbt::parse(&rest[1..])?;
                    rest = r.trim_start().strip_prefix(']').ok_or_else(|| bad(rest))?;
                    steps.push(Step::Like(n));
                }
                '[' => {
                    let (i, r) = rest[1..].split_once(']').ok_or_else(|| bad(rest))?;
                    steps.push(if i.is_empty() { Step::All } else { Step::At(i.trim().parse().map_err(|_| bad(rest))?) });
                    rest = r;
                }
                '{' if steps.is_empty() => {
                    let (n, r) = crate::snbt::parse(rest)?;
                    steps.push(Step::Root(n));
                    rest = r;
                }
                _ => {
                    let name;
                    if c == '"' || c == '\'' {
                        let (n, r) = crate::snbt::parse(rest)?;
                        name = n.as_str().unwrap_or_default().to_owned();
                        rest = r;
                    } else {
                        let end = rest.find([' ', '"', '\'', '[', ']', '.', '{', '}']).unwrap_or(rest.len());
                        name = rest[..end].to_owned();
                        rest = &rest[end..];
                    }
                    if name.is_empty() {
                        return Err(bad(rest));
                    }
                    if rest.starts_with('{') {
                        let (n, r) = crate::snbt::parse(rest)?;
                        rest = r;
                        steps.push(Step::Fitting(name, n));
                    } else {
                        steps.push(Step::Name(name));
                    }
                }
            }
            match rest.chars().next() {
                None => return Ok((Self(steps), "")),
                Some(c) if c.is_whitespace() => return Ok((Self(steps), rest.trim_start())),
                Some('[') => {}
                Some('.') => rest = &rest[1..],
                Some(_) => return Err(bad(rest)),
            }
        }
    }

    /// Everything it leads to.
    pub fn get(&self, from: &Nbt) -> Vec<Nbt> {
        let mut all = vec![from.clone()];
        for s in &self.0 {
            all = all.iter().flat_map(|n| s.below(n)).collect();
            if all.is_empty() {
                break;
            }
        }
        all
    }

    /// Does something to each of the things its last step is about. On the way there it makes what is missing, if asked.
    fn at_end(&self, n: &mut Nbt, make: bool, f: &mut impl FnMut(&mut Nbt, &Step)) {
        fn go(steps: &[Step], n: &mut Nbt, make: bool, f: &mut impl FnMut(&mut Nbt, &Step)) {
            let [s, rest @ ..] = steps else { return };
            if rest.is_empty() {
                return f(n, s);
            }
            let new = || make.then(|| rest[0].home());
            s.each(n, &new, &mut |n| go(rest, n, make, f));
        }
        go(&self.0, n, make, f);
    }

    /// Whether anything is there. Counts it.
    pub fn count(&self, from: &Nbt) -> i32 {
        self.get(from).len() as i32
    }

    /// Puts a value there, and says how much has changed. Nothing if the way there cannot be made.
    pub fn set(&self, to: &mut Nbt, v: &Nbt) -> Option<i32> {
        let (mut n, mut found) = (0, false);
        self.at_end(to, true, &mut |at, s| {
            found = true;
            n += s.put(at, v);
        });
        found.then_some(n)
    }

    pub fn remove(&self, from: &mut Nbt) -> i32 {
        let mut n = 0;
        self.at_end(from, false, &mut |at, s| n += s.take(at));
        n
    }

    /// Everything it leads to, made anew if it is missing, for changing it.
    pub fn each(&self, to: &mut Nbt, new: impl Fn() -> Nbt, mut f: impl FnMut(&mut Nbt)) -> bool {
        let mut any = false;
        self.at_end(to, true, &mut |at, s| {
            s.each(at, &|| Some(new()), &mut |n| {
                any = true;
                f(n);
            });
        });
        any
    }

    /// Puts values into the lists it leads to, and says how many lists that has changed.
    pub fn insert(&self, to: &mut Nbt, at: i32, all: &[Nbt]) -> Result<i32, String> {
        let (mut n, mut wrong) = (0, None);
        let any = self.each(to, || Nbt::List(Vec::new()), |l| {
            if len(l).is_none() {
                wrong = Some(format!("Expected list, got: {}", crate::snbt::show(l)));
                return;
            }
            // Lists of numbers only take numbers.
            let plain = matches!(l, Nbt::List(_));
            let took = as_list(l, |l| {
                let mut i = if at < 0 { l.len() as i32 + at + 1 } else { at };
                if i < 0 || i > l.len() as i32 {
                    wrong = Some(format!("Invalid list index: {at}"));
                    return false;
                }
                let mut took = false;
                for v in all.iter().filter(|v| plain || v.as_int().is_some()) {
                    l.insert(i as usize, v.clone());
                    i += 1;
                    took = true;
                }
                took
            });
            n += (took == Some(true)) as i32;
        });
        match wrong {
            Some(w) => Err(w),
            None if !any => Err("Nothing was found there".into()),
            None => Ok(n),
        }
    }
}

impl Step {
    /// What it needs around it.
    fn home(&self) -> Nbt {
        match self {
            Step::Name(_) | Step::Fitting(..) | Step::Root(_) => Nbt::Compound(Compound::new()),
            Step::At(_) | Step::All | Step::Like(_) => Nbt::List(Vec::new()),
        }
    }

    fn below(&self, n: &Nbt) -> Vec<Nbt> {
        let mut n = n.clone();
        let mut out = Vec::new();
        self.each(&mut n, &|| None, &mut |n| out.push(n.clone()));
        out
    }

    /// Goes to everything that is one step away, or makes it.
    fn each(&self, n: &mut Nbt, new: &dyn Fn() -> Option<Nbt>, f: &mut dyn FnMut(&mut Nbt)) {
        match (self, n) {
            (Step::Name(k), Nbt::Compound(c)) => {
                if c.get(k).is_none()
                    && let Some(v) = new()
                {
                    c.set(k, v);
                }
                if let Some(v) = c.0.iter_mut().find(|e| e.0 == *k) {
                    f(&mut v.1);
                }
            }
            (Step::Fitting(k, want), Nbt::Compound(c)) => {
                if c.get(k).is_none() && new().is_some() {
                    c.set(k, want.clone());
                }
                if let Some(v) = c.0.iter_mut().find(|e| e.0 == *k).filter(|v| holds(&v.1, want)) {
                    f(&mut v.1);
                }
            }
            (Step::Root(want), n @ Nbt::Compound(_)) if holds(n, want) => f(n),
            (Step::Like(want), Nbt::List(l)) => {
                if !l.iter().any(|v| holds(v, want)) && new().is_some() {
                    l.push(want.clone());
                }
                l.iter_mut().filter(|v| holds(v, want)).for_each(f);
            }
            (Step::At(i), n) => {
                as_list(n, |l| {
                    if let Some(i) = index(*i, l.len()) {
                        f(&mut l[i]);
                    }
                });
            }
            (Step::All, n) => {
                as_list(n, |l| {
                    if l.is_empty() {
                        l.extend(new());
                    }
                    l.iter_mut().for_each(f);
                });
            }
            _ => {}
        }
    }

    fn put(&self, n: &mut Nbt, v: &Nbt) -> i32 {
        match (self, n) {
            (Step::Name(k), Nbt::Compound(c)) => {
                let old = c.get(k).is_some_and(|o| same(o, v));
                if !old {
                    c.set(k, v.clone());
                }
                !old as i32
            }
            (Step::Fitting(k, want), Nbt::Compound(c)) => {
                let yes = c.get(k).is_some_and(|o| holds(o, want) && !same(o, v));
                if yes {
                    c.set(k, v.clone());
                }
                yes as i32
            }
            (Step::Like(_), Nbt::List(l)) if l.is_empty() => {
                l.push(v.clone());
                1
            }
            (Step::All, n) if len(n) == Some(0) => {
                as_list(n, |l| l.push(v.clone()));
                1
            }
            (Step::Root(_), _) => 0,
            (s, n) => {
                let mut done = 0;
                s.each(n, &|| None, &mut |o| {
                    if !same(o, v) {
                        *o = v.clone();
                        done += 1;
                    }
                });
                done
            }
        }
    }

    fn take(&self, n: &mut Nbt) -> i32 {
        match (self, n) {
            (Step::Name(k), Nbt::Compound(c)) => c.remove(k).is_some() as i32,
            (Step::Fitting(k, want), Nbt::Compound(c)) => {
                let yes = c.get(k).is_some_and(|o| holds(o, want));
                yes.then(|| c.remove(k));
                yes as i32
            }
            (Step::Like(want), Nbt::List(l)) => {
                let was = l.len();
                l.retain(|v| !holds(v, want));
                (was - l.len()) as i32
            }
            (Step::At(i), n) => as_list(n, |l| index(*i, l.len()).map(|i| l.remove(i)).is_some() as i32).unwrap_or(0),
            (Step::All, n) => as_list(n, |l| std::mem::take(l).len() as i32).unwrap_or(0),
            _ => 0,
        }
    }
}

#[test]
fn ways() {
    let n = |s: &str| crate::snbt::parse(s).unwrap().0;
    let p = |s: &str| Path::read(s).unwrap().0;
    let mut a = n(r#"{a:{b:[1,2,{id:"x",n:3}]},"q r":5,i:[I;1,2]}"#);
    let get = |a: &Nbt, s: &str| p(s).get(a).iter().map(crate::snbt::show).collect::<Vec<_>>().join(" ");
    assert_eq!(get(&a, "a.b[0]"), "1");
    assert_eq!(get(&a, "a.b[-1].n"), "3");
    assert_eq!(get(&a, r#"a.b[{id:"x"}].id"#), "\"x\"");
    assert_eq!(get(&a, "\"q r\""), "5");
    assert_eq!(get(&a, "i[1]"), "2");
    assert_eq!(get(&a, "a{b:[7]}"), "");
    assert_eq!(p("a.b[]").count(&a), 3);
    assert_eq!(Path::read("a.b[{id: 1}] rest of it").unwrap().1, "rest of it");
    assert!(Path::read("a..b").is_err() && Path::read("a[x]").is_err());
    // Missing parts are made on the way.
    assert_eq!(p("new.list[{k:1}].v").set(&mut a, &n("2")), Some(1));
    assert_eq!(get(&a, "new"), "{list: [{k: 1, v: 2}]}");
    assert_eq!(p("new.list[{k:1}].v").set(&mut a, &n("2")), Some(0));
    assert_eq!(p("a.b").insert(&mut a, -1, &[n("9")]), Ok(1));
    assert_eq!(p("a.b").insert(&mut a, 0, &[n("8"), n("7")]), Ok(1));
    assert_eq!(get(&a, "a.b[]"), "8 7 1 2 {id: \"x\", n: 3} 9");
    assert!(p("\"q r\"").insert(&mut a, 0, &[n("1")]).is_err());
    assert_eq!(p("a.b[{id:\"x\"}]").remove(&mut a), 1);
    assert_eq!(p("a.b[]").remove(&mut a), 5);
    assert_eq!(p("i").insert(&mut a, 1, &[n("5")]), Ok(1));
    assert_eq!(get(&a, "i"), "[I; 1, 5, 2]");
    assert_eq!(p("nothing.here").remove(&mut a), 0);
    assert_eq!(get(&a, "nothing"), "");
}
