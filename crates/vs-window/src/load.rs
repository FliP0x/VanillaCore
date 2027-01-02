//! How busy the computer is: every thread of the processor, and the memory.

#[derive(Clone, Debug, Default)]
pub struct Load {
    /// From 0 to 1, for every thread of the processor.
    pub threads: Vec<f32>,
    /// What this program takes of the whole processor.
    pub own: f32,
    /// Bytes this program uses.
    pub memory: u64,
    /// Bytes in use on the computer, and all there are.
    pub used: u64,
    pub total: u64,
}

impl Load {
    pub fn whole(&self) -> f32 {
        self.threads.iter().sum::<f32>() / self.threads.len().max(1) as f32
    }
}

/// Running counts, of which only the difference says something.
#[derive(Default)]
pub struct Meter {
    /// Time awake and all time, for each thread.
    threads: Vec<(u64, u64)>,
    own: u64,
}

impl Meter {
    pub fn read(&mut self) -> Load {
        let (threads, own) = (system::threads(), system::own());
        let mut all = 0;
        let shares = threads.iter().enumerate().map(|(i, n)| {
            let old = self.threads.get(i).copied().unwrap_or(*n);
            let time = n.1.saturating_sub(old.1);
            all += time;
            n.0.saturating_sub(old.0) as f32 / time.max(1) as f32
        });
        let shares = shares.map(|s| s.clamp(0.0, 1.0)).collect();
        let took = if self.threads.is_empty() { 0 } else { own.saturating_sub(self.own) };
        let (memory, used, total) = system::memory();
        (self.threads, self.own) = (threads, own);
        Load { threads: shares, own: (took as f32 / all.max(1) as f32).min(1.0), memory, used, total }
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(class: i32, to: *mut c_void, size: u32, took: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessTimes(p: *mut c_void, made: *mut u64, ended: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        fn K32GetProcessMemoryInfo(p: *mut c_void, to: *mut Counters, size: u32) -> i32;
        fn GlobalMemoryStatusEx(to: *mut Status) -> i32;
    }

    /// `SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION`. The time of the kernel contains the idle time.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Thread {
        idle: u64,
        kernel: u64,
        user: u64,
        more: [u64; 3],
    }

    /// `PROCESS_MEMORY_COUNTERS`.
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        peak: usize,
        now: usize,
        more: [usize; 6],
    }

    /// `MEMORYSTATUSEX`.
    #[repr(C)]
    #[derive(Default)]
    struct Status {
        size: u32,
        percent: u32,
        total: u64,
        free: u64,
        more: [u64; 5],
    }

    pub fn threads() -> Vec<(u64, u64)> {
        let mut all = [Thread::default(); 256];
        let mut took = 0;
        // SAFETY: the place is as large as is said, and of numbers only.
        let bad = unsafe { NtQuerySystemInformation(8, all.as_mut_ptr().cast(), size_of_val(&all) as u32, &mut took) };
        let n = if bad == 0 { took as usize / size_of::<Thread>() } else { 0 };
        all[..n].iter().map(|t| (t.kernel.saturating_sub(t.idle) + t.user, t.kernel + t.user)).collect()
    }

    pub fn own() -> u64 {
        let (mut a, mut b, mut kernel, mut user) = (0, 0, 0, 0);
        // SAFETY: four places for four numbers.
        unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut kernel, &mut user) };
        kernel + user
    }

    pub fn memory() -> (u64, u64, u64) {
        let mut own = Counters { size: size_of::<Counters>() as u32, ..Default::default() };
        let mut all = Status { size: size_of::<Status>() as u32, ..Default::default() };
        // SAFETY: both say how large they are.
        unsafe {
            K32GetProcessMemoryInfo(GetCurrentProcess(), &mut own, own.size);
            GlobalMemoryStatusEx(&mut all);
        }
        (own.now as u64, all.total.saturating_sub(all.free), all.total)
    }
}

#[cfg(not(windows))]
mod system {
    fn read(file: &str) -> String {
        std::fs::read_to_string(file).unwrap_or_default()
    }

    pub fn threads() -> Vec<(u64, u64)> {
        let text = read("/proc/stat");
        let lines = text.lines().filter(|l| l.starts_with("cpu") && !l.starts_with("cpu "));
        lines.map(|l| {
            // user nice system idle iowait irq softirq steal
            let n: Vec<u64> = l.split_whitespace().skip(1).take(8).filter_map(|n| n.parse().ok()).collect();
            let all: u64 = n.iter().sum();
            (all - n.iter().skip(3).take(2).sum::<u64>(), all)
        })
        .collect()
    }

    pub fn own() -> u64 {
        let text = read("/proc/self/stat");
        let after = text.rsplit_once(')').map_or("", |t| t.1);
        after.split_whitespace().skip(11).take(2).filter_map(|n| n.parse::<u64>().ok()).sum()
    }

    pub fn memory() -> (u64, u64, u64) {
        let line = |text: &str, key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) * 1024;
        let all = read("/proc/meminfo");
        let total = line(&all, "MemTotal:");
        (line(&read("/proc/self/status"), "VmRSS:"), total.saturating_sub(line(&all, "MemAvailable:")), total)
    }
}

#[test]
fn reads_this_computer() {
    let mut m = Meter::default();
    m.read();
    let end = std::time::Instant::now() + std::time::Duration::from_millis(300);
    while std::time::Instant::now() < end {}
    let l = m.read();
    assert!(!l.threads.is_empty() && l.threads.iter().all(|t| (0.0..=1.0).contains(t)));
    assert!(l.own > 0.0 && l.memory > 100_000 && l.used < l.total, "{l:?}");
}
