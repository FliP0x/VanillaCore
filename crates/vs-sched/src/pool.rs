//! A fixed set of worker threads with task priorities.
//!
//! Workers take islands first, then supporting work. Background work such as terrain generation has
//! threads of its own, which only get the time that the tick leaves. Each island is moved to the worker that ticks it, so no
//! other thread can touch it and no locks on world data are needed.

use std::{
    any::Any,
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex, MutexGuard, atomic::{AtomicUsize, Ordering}, mpsc},
    thread::JoinHandle,
    time::{Duration, Instant},
};

type Task = Box<dyn FnOnce() + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    /// Must finish for the current tick.
    Critical,
    /// Helps the current tick, such as building packets.
    Support,
    /// Background work that others wait for, such as the last steps of a chunk.
    Soon,
    /// Terrain generation, saving, compression.
    Background,
}

const KINDS: usize = Priority::Background as usize + 1;
const FIRST_BACKGROUND: usize = Priority::Soon as usize;

#[derive(Default)]
struct Queues {
    waiting: [VecDeque<Task>; KINDS],
    stopping: bool,
}

struct Shared {
    queues: Mutex<Queues>,
    wake: Condvar,
    wake_background: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queues> {
        // Tasks never run while the lock is held, so a poisoned lock still guards valid queues.
        self.queues.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Pool {
    shared: Arc<Shared>,
    /// How many of the threads work on ticks.
    crew: usize,
    workers: Vec<JoinHandle<()>>,
}

/// One piece of work that several threads take parts of.
struct Joint {
    next: AtomicUsize,
    parts: usize,
    /// Only valid while `gate` is open or somebody is inside.
    run: *const (dyn Fn(usize) + Sync),
    gate: Mutex<Gate>,
    left: Condvar,
}

#[derive(Default)]
struct Gate {
    closed: bool,
    inside: usize,
    failure: Option<Box<dyn Any + Send>>,
}

// SAFETY: `run` points to something `Sync`, and `gate` decides when it may be used.
unsafe impl Send for Joint {}
unsafe impl Sync for Joint {}

impl Joint {
    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Helps, unless everything is done already.
    fn help(&self) {
        {
            let mut g = self.gate();
            if g.closed {
                return;
            }
            g.inside += 1;
        }
        // SAFETY: `Pool::share` closes the gate and waits until nobody is inside before `run` goes away.
        let run = unsafe { &*self.run };
        let went = catch_unwind(AssertUnwindSafe(|| self.take_parts(run)));
        let mut g = self.gate();
        g.inside -= 1;
        if let Err(e) = went {
            g.failure = Some(e);
        }
        if g.inside == 0 {
            self.left.notify_all();
        }
    }

    fn take_parts(&self, run: &(dyn Fn(usize) + Sync)) {
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            if i >= self.parts {
                return;
            }
            run(i);
        }
    }
}

/// Work done by one tick across all workers.
#[derive(Clone, Copy, Debug, Default)]
pub struct TickReport {
    /// Time from start until the last island finished.
    pub elapsed: Duration,
    /// Sum of all island times.
    pub total_work: Duration,
    /// The slowest island. No number of workers can make the tick shorter than this.
    pub slowest: Duration,
}

/// An island's code panicked. The world state is incomplete, so the server must stop.
#[derive(Debug)]
pub struct IslandPanic {
    pub island: usize,
    pub message: String,
}

fn panic_message(e: Box<dyn Any + Send>) -> String {
    match e.downcast::<String>() {
        Ok(s) => *s,
        Err(e) => e.downcast_ref::<&str>().unwrap_or(&"unknown panic").to_string(),
    }
}

impl Pool {
    /// `background` is the number of threads for background work.
    pub fn new(workers: usize, background: usize) -> Self {
        assert!(workers > 0 && background > 0);
        let shared = Arc::new(Shared {
            queues: Mutex::default(),
            wake: Condvar::new(),
            wake_background: Condvar::new(),
        });
        let crew = workers;
        let workers = (0..workers + background)
            .map(|i| {
                let shared = shared.clone();
                std::thread::Builder::new()
                    .name(if i < workers { format!("vs-worker-{i}") } else { format!("vs-background-{}", i - workers) })
                    .spawn(move || {
                        if i < workers {
                            work(&shared, 0..FIRST_BACKGROUND, &shared.wake);
                        } else {
                            step_back();
                            work(&shared, FIRST_BACKGROUND..KINDS, &shared.wake_background);
                        }
                    })
                    .expect("could not start a worker thread")
            })
            .collect();
        Self { shared, crew, workers }
    }

    pub fn submit(&self, priority: Priority, task: impl FnOnce() + Send + 'static) {
        self.shared.lock().waiting[priority as usize].push_back(Box::new(task));
        if priority as usize >= FIRST_BACKGROUND { &self.shared.wake_background } else { &self.shared.wake }.notify_one();
    }

    /// Calls `run` with every number below `parts`, on this thread and on idle workers, and waits until all are done.
    /// Which thread gets which number is up to chance, so the result must not depend on it.
    pub fn share(&self, parts: usize, run: impl Fn(usize) + Sync) {
        let helpers = self.crew.min(parts.saturating_sub(1));
        if helpers == 0 {
            return (0..parts).for_each(run);
        }
        let run: &(dyn Fn(usize) + Sync) = &run;
        // SAFETY: only the lifetime changes. Below, this waits until nobody uses `run` any more, even after a panic.
        let run_ptr = unsafe { std::mem::transmute::<*const (dyn Fn(usize) + Sync + '_), *const (dyn Fn(usize) + Sync + 'static)>(run) };
        let joint = Arc::new(Joint { next: AtomicUsize::new(0), parts, run: run_ptr, gate: Mutex::default(), left: Condvar::new() });
        {
            let mut q = self.shared.lock();
            for _ in 0..helpers {
                let j = joint.clone();
                q.waiting[Priority::Support as usize].push_back(Box::new(move || j.help()));
            }
        }
        if helpers >= self.crew {
            self.shared.wake.notify_all();
        } else {
            (0..helpers).for_each(|_| self.shared.wake.notify_one());
        }
        let went = catch_unwind(AssertUnwindSafe(|| joint.take_parts(run)));
        let mut g = joint.gate();
        g.closed = true;
        while g.inside > 0 {
            g = joint.left.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        let failure = g.failure.take();
        drop(g);
        if let Err(e) = went.and(failure.map_or(Ok(()), Err)) {
            std::panic::resume_unwind(e);
        }
    }

    /// `run` for every item, with the answers in order. `size` items go to a thread at once.
    pub fn map<T: Sync, R: Send>(&self, items: &[T], size: usize, run: impl Fn(&T) -> R + Sync) -> Vec<R> {
        let groups: Vec<Mutex<Vec<R>>> = items.chunks(size).map(|_| Mutex::default()).collect();
        self.share(groups.len(), |i| {
            let done: Vec<R> = items[i * size..].iter().take(size).map(&run).collect();
            *groups[i].lock().unwrap_or_else(|e| e.into_inner()) = done;
        });
        groups.into_iter().flat_map(|g| g.into_inner().unwrap_or_else(|e| e.into_inner())).collect()
    }

    /// Like `map`, for things that change.
    pub fn map_mut<T: Send, R: Send>(&self, items: &mut [T], size: usize, run: impl Fn(&mut T) -> R + Sync) -> Vec<R> {
        let groups: Vec<Mutex<(&mut [T], Vec<R>)>> = items.chunks_mut(size).map(|g| Mutex::new((g, Vec::new()))).collect();
        self.share(groups.len(), |i| {
            let mut g = groups[i].lock().unwrap_or_else(|e| e.into_inner());
            let done = g.0.iter_mut().map(&run).collect();
            g.1 = done;
        });
        groups.into_iter().flat_map(|g| g.into_inner().unwrap_or_else(|e| e.into_inner()).1).collect()
    }

    /// Ticks every island and waits for all of them. Islands come back in their original order.
    ///
    /// `cost` holds expected times, usually from the previous tick. Expensive islands start
    /// first; this affects speed only, never the result.
    pub fn tick<I: Send + 'static>(
        &self,
        islands: Vec<I>,
        cost: impl Fn(&I) -> Duration,
        run: impl Fn(&mut I) + Send + Sync + 'static,
    ) -> Result<(Vec<I>, TickReport), IslandPanic> {
        let start = Instant::now();
        let count = islands.len();
        let run = Arc::new(run);
        let (send, receive) = mpsc::channel();

        let mut order: Vec<(Duration, usize, I)> = islands
            .into_iter()
            .enumerate()
            .map(|(i, island)| (cost(&island), i, island))
            .collect();
        order.sort_by_key(|(c, i, _)| (std::cmp::Reverse(*c), *i));

        {
            let mut q = self.shared.lock();
            for (_, i, mut island) in order {
                let (run, send) = (run.clone(), send.clone());
                q.waiting[Priority::Critical as usize].push_back(Box::new(move || {
                    let begin = Instant::now();
                    let result = catch_unwind(AssertUnwindSafe(|| run(&mut island)));
                    let result = result.map(|()| island).map_err(panic_message);
                    // The receiver is gone only if the tick already failed.
                    let _ = send.send((i, begin.elapsed(), result));
                }));
            }
        }
        drop(send);
        self.shared.wake.notify_all();

        let mut done: Vec<Option<I>> = (0..count).map(|_| None).collect();
        let mut report = TickReport::default();
        let mut failure: Option<IslandPanic> = None;
        for (i, took, result) in receive {
            report.total_work += took;
            report.slowest = report.slowest.max(took);
            match result {
                Ok(island) => done[i] = Some(island),
                Err(message) => failure = Some(IslandPanic { island: i, message }),
            }
        }
        if let Some(f) = failure {
            return Err(f);
        }
        report.elapsed = start.elapsed();
        let islands: Vec<I> = done.into_iter().flatten().collect();
        assert_eq!(islands.len(), count, "a worker lost an island");
        Ok((islands, report))
    }
}

impl Drop for Pool {
    /// Finishes all waiting work first, so that queued saves are not lost.
    fn drop(&mut self) {
        self.shared.lock().stopping = true;
        self.shared.wake.notify_all();
        self.shared.wake_background.notify_all();
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

/// Lets other threads go first, so that background work may use every core without slowing the tick.
#[cfg(windows)]
fn step_back() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut std::ffi::c_void;
        fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
    }
    const BELOW_NORMAL: i32 = -1;
    // SAFETY: both calls only concern the calling thread, whose handle is always valid.
    unsafe { SetThreadPriority(GetCurrentThread(), BELOW_NORMAL) };
}

#[cfg(not(windows))]
fn step_back() {}

/// Takes tasks from some of the queues, the first ones first.
fn work(shared: &Shared, from: std::ops::Range<usize>, wake: &Condvar) {
    let mut q = shared.lock();
    loop {
        let Some(task) = q.waiting[from.clone()].iter_mut().find_map(VecDeque::pop_front) else {
            if q.stopping {
                return;
            }
            q = wake.wait(q).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        drop(q);
        // Islands report their own panics. For other tasks the panic hook has printed the
        // message already, and the worker must survive.
        let _ = catch_unwind(AssertUnwindSafe(task));
        q = shared.lock();
    }
}
