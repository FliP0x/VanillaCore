//! Compares this crate with answers from Mojang's own classes.
//! Create them first with `tools/oracle/generate.ps1`.

use vs_math::{hash::*, java, mth, random::*};

struct Reader {
    data: Vec<u8>,
    at: usize,
}

impl Reader {
    fn open(name: &str) -> Self {
        let path = format!(
            "{}/../../reference/26.4.1/oracle/{name}.bin",
            env!("CARGO_MANIFEST_DIR")
        );
        let data = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e}. Run tools/oracle/generate.ps1 first"));
        assert!(!data.is_empty());
        Self { data, at: 0 }
    }
    fn long(&mut self) -> i64 {
        let v = i64::from_be_bytes(self.data[self.at..self.at + 8].try_into().unwrap());
        self.at += 8;
        v
    }
    fn int(&mut self) -> i32 {
        self.long() as i32
    }
    fn double(&mut self) -> f64 {
        f64::from_bits(self.long() as u64)
    }
    fn done(&self) -> bool {
        self.at == self.data.len()
    }
}

fn sequence(r: &mut Reader, rng: &mut impl RandomSource, gaussian_misses: &mut u32) {
    for i in 0..900 {
        let bound = r.int();
        assert_eq!(rng.next_int() as i64, r.long());
        assert_eq!(rng.next_int_bounded(bound) as i64, r.long(), "bound {bound}");
        assert_eq!(rng.next_int_bounded(1 << (i % 31)) as i64, r.long());
        assert_eq!(rng.next_long(), r.long());
        assert_eq!(rng.next_bool() as i64, r.long());
        assert_eq!(rng.next_float().to_bits() as i64, r.long());
        assert_eq!(rng.next_double().to_bits() as i64, r.long());
        *gaussian_misses += (rng.next_gaussian().to_bits() as i64 != r.long()) as u32;
    }
}

const NAMES: [&str; 5] = ["minecraft:terrain", "minecraft:ore_iron", "octave_-7", "", "žluťoučký"];

macro_rules! generator_test {
    ($test:ident, $file:literal, $ty:ty) => {
        #[test]
        fn $test() {
            let mut r = Reader::open($file);
            let mut misses = 0;
            while !r.done() {
                let seed = r.long();
                sequence(&mut r, &mut <$ty>::new(seed), &mut misses);
                let mut base = <$ty>::new(seed);
                assert_eq!(base.fork().next_long(), r.long());
                let p = base.fork_positional();
                let (x, y, z) = (r.int(), r.int(), r.int());
                assert_eq!(p.at(x, y, z).next_long(), r.long());
                for name in NAMES {
                    assert_eq!(p.from_hash_of(name).next_long(), r.long(), "{name}");
                }
            }
            assert_eq!(misses, 0, "gaussian values that differ, of 180000");
        }
    };
}
generator_test!(legacy_random_matches_java, "legacy", LegacyRandom);
generator_test!(xoroshiro_random_matches_java, "xoroshiro", XoroshiroRandom);

#[test]
fn mth_matches_java() {
    let mut r = Reader::open("mth");
    for i in 0..65536 {
        let v = mth::sin((i as f64 + 0.5) / 10430.378350470453);
        assert_eq!(v.to_bits() as i32 as i64, r.long(), "sine table entry {i}");
    }
    while !r.done() {
        let (a, b) = (r.double(), r.double());
        assert_eq!(mth::sin(a).to_bits() as i32 as i64, r.long(), "sin {a}");
        assert_eq!(mth::cos(a).to_bits() as i32 as i64, r.long(), "cos {a}");
        assert_eq!(mth::atan2(a, b).to_bits() as i64, r.long(), "atan2 {a} {b}");
    }
}

#[test]
fn redstone_dust_update_order_matches_java() {
    // Direction.values(): down, up, north, south, west, east
    const DIRS: [(i32, i32, i32); 6] =
        [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
    let mut r = Reader::open("wire_order");
    while !r.done() {
        let p = BlockPos::new(r.int(), r.int(), r.int());
        let mut set = JavaHashSet::new();
        set.insert(p);
        for (x, y, z) in DIRS {
            set.insert(BlockPos::new(p.x + x, p.y + y, p.z + z));
        }
        for q in set.iter() {
            assert_eq!([q.x - p.x, q.y - p.y, q.z - p.z], [r.int(), r.int(), r.int()], "{p:?}");
        }
    }
}

#[test]
fn java_math_matches_java() {
    let mut r = Reader::open("java_math");
    let names = ["log", "sin", "cos", "pow", "atan2", "asin", "acos"];
    let mut misses = [0; 7];
    while !r.done() {
        let (u, a, b) = (r.double(), r.double(), r.double());
        let got = [
            java::log(u),
            java::sin(a),
            java::cos(a),
            java::pow(u * 100.0, b / 20.0),
            java::atan2(a, b),
            java::asin(u),
            java::acos(u),
        ];
        for (miss, got) in misses.iter_mut().zip(got) {
            *miss += (got.to_bits() as i64 != r.long()) as u32;
        }
    }
    assert_eq!(misses, [0; 7], "differences of 300000 each, for {names:?}");
}

#[test]
fn java_math_edge_cases_match_java() {
    const NAN: u64 = 0x7ff8000000000000;
    let mut r = Reader::open("java_math_edges");
    // Java does not define which NaN it returns, so all NaNs count as equal.
    let same = |x: f64, want: i64| {
        let bits = |v: f64| if v.is_nan() { NAN } else { v.to_bits() };
        bits(x) == bits(f64::from_bits(want as u64))
    };
    while !r.done() {
        let (a, b) = (r.double(), r.double());
        assert!(same(java::log(a), r.long()), "log {a:e}");
        assert!(same(java::sin(a), r.long()), "sin {a:e}");
        assert!(same(java::cos(a), r.long()), "cos {a:e}");
        assert!(same(java::pow(a, b), r.long()), "pow {a:e} {b:e}");
    }
}

#[test]
fn crowded_hash_sets() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1/oracle/sets.txt");
    let Ok(text) = std::fs::read_to_string(file) else { return };
    let mut r = 1i64;
    let mut next = |n: i32| {
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (r as u64 >> 33) as i32 % n
    };
    let mut checked = 0;
    for (round, want) in text.lines().enumerate() {
        let want: i64 = want.trim().parse().unwrap();
        let wide = [next(24) + 1, next(24) + 1, next(24) + 1];
        // Steps between positions make buckets crowded.
        let step = 1 << (round % 7);
        let mut set = JavaHashSet::new();
        for _ in 0..40 + round % 400 {
            let p = wide.map(&mut next);
            set.insert(BlockPos::new(p[0] * step, p[1], p[2] * step - 9000));
        }
        // Zero stands for sets where Java's order is up to chance.
        if want != 0 {
            let all = set.iter().fold(0i64, |a, p| a.wrapping_mul(31).wrapping_add(p.x as i64 + p.y as i64 * 1000 + p.z as i64 * 1000000));
            assert_eq!(all, want, "round {round} with {}", set.len());
            checked += 1;
        }
    }
    assert!(checked > 500, "only {checked} sets");
}
