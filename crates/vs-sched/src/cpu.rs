//! What processor this is, and how much of it to use.

/// A core with the numbers of its threads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Core {
    pub threads: Vec<u32>,
    /// Higher is faster, where a processor has different kinds.
    pub class: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cpu {
    pub name: String,
    /// The cores this program may use.
    pub cores: Vec<Core>,
}

/// How many threads to start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub cores: usize,
    pub threads: usize,
    /// For the tick, besides the main thread.
    pub workers: usize,
    /// For work that can wait, which gives way to the tick.
    pub background: usize,
}

impl Cpu {
    pub fn detect() -> Self {
        let mut cores = system::cores();
        if cores.is_empty() {
            // Nothing is known about pairs of threads, so each counts as a core.
            let n = std::thread::available_parallelism().map_or(4, |n| n.get());
            cores = (0..n as u32).map(|i| Core { threads: vec![i], class: 0 }).collect();
        }
        Self { name: name(), cores }
    }

    pub fn threads(&self) -> usize {
        self.cores.iter().map(|c| c.threads.len()).sum()
    }

    /// Keeps the program on this many cores; 0 means all. The fastest ones go first, and among equal ones the last, since
    /// systems like to use the first ones for themselves.
    pub fn limit(&self, wanted: usize) -> Plan {
        let mut chosen: Vec<&Core> = self.cores.iter().collect();
        if wanted > 0 && wanted < chosen.len() {
            chosen.sort_by_key(|c| (c.class, c.threads.first().copied()));
            chosen.drain(..chosen.len() - wanted);
            system::stay_on(&chosen.iter().flat_map(|c| c.threads.iter().copied()).collect::<Vec<_>>());
        }
        Self::plan(chosen.len(), chosen.iter().map(|c| c.threads.len()).sum())
    }

    fn plan(cores: usize, threads: usize) -> Plan {
        // On Windows background threads give way to the others, so they may have nearly everything.
        let background = if cfg!(windows) { threads.saturating_sub(2) } else { threads / 2 };
        Plan { cores, threads, workers: cores.saturating_sub(1).max(1), background: background.max(1) }
    }
}

#[cfg(target_arch = "x86_64")]
fn name() -> String {
    use std::arch::x86_64::__cpuid;
    #[allow(unused_unsafe)]
    // SAFETY: every 64 bit x86 processor has this instruction.
    let ask = |n| unsafe { __cpuid(n) };
    if ask(0x8000_0000).eax < 0x8000_0004 {
        return "unknown processor".into();
    }
    let bytes: Vec<u8> = (0x8000_0002..=0x8000_0004).map(ask).flat_map(|r| [r.eax, r.ebx, r.ecx, r.edx]).flat_map(u32::to_le_bytes).take_while(|b| *b != 0).collect();
    String::from_utf8_lossy(&bytes).split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(not(target_arch = "x86_64"))]
fn name() -> String {
    format!("{} processor", std::env::consts::ARCH)
}

#[cfg(windows)]
mod system {
    use super::Core;
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessAffinityMask(process: *mut c_void, own: *mut usize, system: *mut usize) -> i32;
        fn SetProcessAffinityMask(process: *mut c_void, mask: usize) -> i32;
        fn GetLogicalProcessorInformationEx(kind: i32, buffer: *mut u8, len: *mut u32) -> i32;
    }

    /// The threads this program may use. Computers with more than 64 put them into groups; then this is about one of them.
    fn allowed() -> usize {
        let (mut own, mut all) = (0, 0);
        // SAFETY: both pointers are to numbers that live until the call returns.
        let ok = unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut own, &mut all) };
        if ok == 0 { 0 } else { own }
    }

    pub fn cores() -> Vec<Core> {
        const CORES: i32 = 0;
        let allowed = allowed();
        let mut len = 0;
        // SAFETY: without a buffer it only says how much room it needs.
        unsafe { GetLogicalProcessorInformationEx(CORES, std::ptr::null_mut(), &mut len) };
        let mut b = vec![0u8; len as usize];
        // SAFETY: the buffer is as long as `len` says.
        if allowed == 0 || unsafe { GetLogicalProcessorInformationEx(CORES, b.as_mut_ptr(), &mut len) } == 0 {
            return Vec::new();
        }
        parse(&b[..(len as usize).min(b.len())], allowed)
    }

    /// Entries: kind and length, 4 bytes each; then flags and class, 1 byte each, 20 unused, the number of groups in 2, and
    /// for each group a mask in 8 bytes and its number in 2.
    fn parse(mut b: &[u8], allowed: usize) -> Vec<Core> {
        let mut out = Vec::new();
        while b.len() >= 48 {
            let len = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
            if len < 48 || len > b.len() {
                break;
            }
            let mask = b[32..40].iter().rev().fold(0usize, |a, c| a << 8 | *c as usize) & allowed;
            let group = u16::from_le_bytes([b[40], b[41]]);
            if group == 0 && mask != 0 {
                out.push(Core { threads: (0..64).filter(|i| mask >> i & 1 != 0).collect(), class: b[9] });
            }
            b = &b[len..];
        }
        out
    }

    pub fn stay_on(threads: &[u32]) {
        let mask = threads.iter().fold(0usize, |m, t| m | 1 << t);
        // SAFETY: this only concerns this program.
        unsafe { SetProcessAffinityMask(GetCurrentProcess(), mask) };
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::Core;
    use std::collections::BTreeMap;

    unsafe extern "C" {
        fn sched_setaffinity(pid: i32, len: usize, mask: *const u64) -> i32;
        fn sched_getaffinity(pid: i32, len: usize, mask: *mut u64) -> i32;
    }

    pub fn cores() -> Vec<Core> {
        let mut mask = [0u64; 16];
        // SAFETY: the mask is as long as said. 0 is the calling thread, and this runs before there are others.
        if unsafe { sched_getaffinity(0, size_of_val(&mask), mask.as_mut_ptr()) } < 0 {
            return Vec::new();
        }
        let read = |t: u32, what: &str| std::fs::read_to_string(format!("/sys/devices/system/cpu/cpu{t}/{what}")).ok()?.trim().parse::<u64>().ok();
        let mut found: BTreeMap<(u64, u64), Vec<u32>> = BTreeMap::new();
        for t in (0..1024).filter(|t| mask[*t as usize / 64] >> (t % 64) & 1 != 0) {
            let Some(core) = read(t, "topology/core_id") else { return Vec::new() };
            found.entry((read(t, "topology/physical_package_id").unwrap_or(0), core)).or_default().push(t);
        }
        let speeds: Vec<u64> = found.values().map(|t| read(t[0], "cpufreq/cpuinfo_max_freq").unwrap_or(0)).collect();
        let most = speeds.iter().copied().max().unwrap_or(0);
        // Cores of one kind differ a little as well.
        found.into_values().zip(speeds).map(|(threads, s)| Core { threads, class: (s * 5 >= most * 4) as u8 }).collect()
    }

    pub fn stay_on(threads: &[u32]) {
        let mut mask = [0u64; 16];
        threads.iter().for_each(|t| mask[*t as usize / 64] |= 1 << (t % 64));
        // SAFETY: as above. Threads started later inherit it.
        unsafe { sched_setaffinity(0, size_of_val(&mask), mask.as_ptr()) };
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    pub fn cores() -> Vec<super::Core> {
        Vec::new()
    }

    pub fn stay_on(_: &[u32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_makes_sense() {
        let c = Cpu::detect();
        println!("{c:?}");
        assert!(!c.name.is_empty() && !c.cores.is_empty());
        // Fewer when somebody has limited this program to some cores.
        assert!(c.threads() <= std::thread::available_parallelism().unwrap().get());
        let all = c.limit(0);
        assert_eq!((all.cores, all.threads), (c.cores.len(), c.threads()));
        assert_eq!(c.limit(999), all);
    }

    #[test]
    fn there_is_always_somebody_to_work() {
        assert_eq!(Cpu::plan(1, 1), Plan { cores: 1, threads: 1, workers: 1, background: 1 });
        assert_eq!(Cpu::plan(12, 24).workers, 11);
    }
}
