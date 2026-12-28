use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
        mpsc,
    },
    time::Duration,
};
use vs_math::random::{LegacyRandom, RandomSource, mix_stafford13};
use vs_sched::{islands::*, pool::*};

/// A stand-in for world state: order-sensitive, random, and able to change the island layout.
#[derive(Clone)]
struct Chunk {
    pos: ChunkPos,
    value: i64,
}

struct Island {
    chunks: Vec<Chunk>,
    random: LegacyRandom,
}

fn tick_island(island: &mut Island) {
    for _ in 0..20 {
        for i in 0..island.chunks.len() {
            // Each chunk depends on what its neighbor became earlier in this same tick.
            let j = island.random.next_int_bounded(island.chunks.len() as i32) as usize;
            let other = island.chunks[j].value;
            let c = &mut island.chunks[i];
            c.value = mix_stafford13(c.value ^ other.rotate_left(7)).wrapping_add(island.random.next_long());
        }
    }
}

fn simulate(workers: usize, ticks: u64) -> (i64, usize, usize) {
    let pool = Pool::new(workers, 1);
    let mut world: Vec<Chunk> = Vec::new();
    let (mut fewest, mut most) = (usize::MAX, 0);
    for tick in 0..ticks {
        // Eight walking players load the chunks around them, so islands merge and split.
        let mut loaded = std::collections::BTreeSet::new();
        for p in 0..8i32 {
            let t = tick as i32;
            let (px, pz) = (p * 9 - (p - 4) * (t % 40) / 4, (p % 3) * 5 - (t / 10) % 6);
            for x in -2..=2 {
                for z in -2..=2 {
                    loaded.insert(ChunkPos::new(px + x, pz + z));
                }
            }
        }
        world.retain(|c| loaded.contains(&c.pos));
        for pos in &loaded {
            if !world.iter().any(|c| c.pos == *pos) {
                world.push(Chunk { pos: *pos, value: (pos.x as i64) << 32 ^ pos.z as i64 });
            }
        }
        world.sort_by_key(|c| c.pos);

        let islands: Vec<Island> = find_islands(loaded)
            .into_iter()
            .map(|chunks| {
                let seed = (chunks[0].x as i64) << 32 ^ chunks[0].z as i64 ^ (tick as i64) << 20;
                let find = |p: ChunkPos| world[world.binary_search_by_key(&p, |c| c.pos).unwrap()].clone();
                Island {
                    chunks: chunks.into_iter().map(find).collect(),
                    random: LegacyRandom::new(mix_stafford13(seed)),
                }
            })
            .collect();
        fewest = fewest.min(islands.len());
        most = most.max(islands.len());
        let (islands, _) = pool.tick(islands, |i| Duration::from_nanos(i.chunks.len() as u64), tick_island).unwrap();
        world = islands.into_iter().flat_map(|i| i.chunks).collect();
        world.sort_by_key(|c| c.pos);
    }
    let hash = world.iter().fold(0, |h, c| mix_stafford13(h ^ c.value));
    (hash, fewest, most)
}

#[test]
fn worker_count_never_changes_the_result() {
    let one = simulate(1, 400);
    assert!(one.1 < one.2, "the test must cover merging and splitting, got {one:?}");
    for workers in [2, 3, 6] {
        for _ in 0..3 {
            assert_eq!(simulate(workers, 400), one, "{workers} workers");
        }
    }
}

#[test]
fn idle_workers_take_background_work_while_one_island_is_slow() {
    let pool = Pool::new(3, 2);
    let done = Arc::new(AtomicUsize::new(0));
    for _ in 0..50 {
        let done = done.clone();
        pool.submit(Priority::Background, move || {
            done.fetch_add(1, SeqCst);
        });
    }
    // The slow island finishes only after the others have done all the background work.
    let seen = done.clone();
    let (_, report) = pool
        .tick(vec![()], |_| Duration::ZERO, move |_| {
            let begin = std::time::Instant::now();
            while seen.load(SeqCst) < 50 {
                assert!(begin.elapsed() < Duration::from_secs(10), "nobody helped");
                std::thread::yield_now();
            }
        })
        .unwrap();
    assert_eq!(done.load(SeqCst), 50);
    assert!(report.elapsed >= report.slowest);
}

#[test]
fn background_work_leaves_workers_free_for_the_tick() {
    let pool = Pool::new(2, 1);
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Arc::new(std::sync::Mutex::new(blocked));
    for _ in 0..2 {
        let blocked = blocked.clone();
        pool.submit(Priority::Background, move || {
            let _ = blocked.lock().unwrap().recv_timeout(Duration::from_secs(10));
        });
    }
    let begin = std::time::Instant::now();
    pool.tick(vec![1, 2, 3], |_| Duration::ZERO, |i| *i += 1).unwrap();
    assert!(begin.elapsed() < Duration::from_secs(5), "the tick waited for background work");
    drop(release);
}

#[test]
fn islands_keep_their_order_and_panics_are_reported() {
    let pool = Pool::new(4, 1);
    let (v, _) = pool
        .tick((0..100).collect(), |i| Duration::from_nanos(*i), |i| *i *= 2)
        .unwrap();
    assert_eq!(v, (0..100).map(|i| i * 2).collect::<Vec<u64>>());
    let err = pool
        .tick(vec![0, 1, 2], |_| Duration::ZERO, |i| assert_ne!(*i, 1, "broken island"))
        .unwrap_err();
    assert_eq!(err.island, 1);
    assert!(err.message.contains("broken island"));
    // The pool still works afterwards.
    assert_eq!(pool.tick(vec![7], |_| Duration::ZERO, |_| ()).unwrap().0, vec![7]);
}

/// Cost of handing out work, with nothing inside. Run in release mode with `--ignored --nocapture`.
#[test]
#[ignore = "measurement, not a pass/fail check"]
fn measure_overhead() {
    for workers in [1, 4, 5, 6] {
        let pool = Pool::new(workers, 1);
        for count in [1usize, 20, 100, 500] {
            let mut islands: Vec<u64> = vec![0; count];
            let mut history = vs_sched::profile::TickHistory::new(3000);
            for _ in 0..3000 {
                let (back, report) = pool.tick(islands, |_| Duration::ZERO, |i| *i += 1).unwrap();
                islands = back;
                history.record(report.elapsed);
            }
            let s = history.summary(Duration::from_millis(50)).unwrap();
            println!("{workers} workers, {count:3} islands: p50 {:?} p99 {:?}", s.p50, s.p99);
        }
    }
}

#[test]
fn shared_work_is_done_once_each_and_in_order() {
    use std::sync::atomic::{AtomicU32, Ordering};
    let pool = Pool::new(5, 1);
    for parts in [0, 1, 2, 7, 300] {
        for _ in 0..200 {
            // Borrowed from this function, which `share` must not outlive.
            let count: Vec<AtomicU32> = (0..parts).map(|_| AtomicU32::new(0)).collect();
            pool.share(parts, |i| _ = count[i].fetch_add(1, Ordering::Relaxed));
            assert!(count.iter().all(|c| c.load(Ordering::Relaxed) == 1));
        }
    }
    let items: Vec<u64> = (0..1000).collect();
    assert_eq!(pool.map(&items, 7, |i| i * i), items.iter().map(|i| i * i).collect::<Vec<_>>());
}

#[test]
fn a_panic_in_shared_work_comes_out_after_all_are_done() {
    let pool = Pool::new(4, 1);
    for bad in 0..20 {
        let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pool.share(20, |i| assert!(i != bad, "part {i} broke"))));
        assert!(went.is_err());
    }
    // Everybody is still there.
    assert_eq!(pool.map(&[1, 2, 3], 1, |i| i + 1), [2, 3, 4]);
}

#[test]
fn islands_can_share_their_work() {
    let pool = std::sync::Arc::new(Pool::new(3, 1));
    let p = pool.clone();
    // More islands than workers, all of which ask for help at the same time.
    let (done, _) = pool.tick((0..12u64).collect(), |_| Default::default(), move |i: &mut u64| {
        let items: Vec<u64> = (0..500).collect();
        *i = p.map(&items, 10, |k| k * *i).iter().sum();
    }).unwrap();
    assert_eq!(done, (0..12).map(|i| i * 124750).collect::<Vec<u64>>());
}
