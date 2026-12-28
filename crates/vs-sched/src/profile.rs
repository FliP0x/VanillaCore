//! Tick time measurement.

use std::time::Duration;

/// Durations of the most recent ticks.
pub struct TickHistory {
    samples: Vec<Duration>,
    capacity: usize,
    next: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickSummary {
    pub p50: Duration,
    pub p95: Duration,
    pub p99: Duration,
    pub max: Duration,
    pub over_budget: usize,
    pub ticks: usize,
}

impl TickHistory {
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0);
        Self { samples: Vec::with_capacity(capacity), capacity, next: 0 }
    }

    pub fn record(&mut self, tick: Duration) {
        if self.samples.len() < self.capacity {
            self.samples.push(tick);
        } else {
            self.samples[self.next] = tick;
        }
        self.next = (self.next + 1) % self.capacity;
    }

    pub fn summary(&self, budget: Duration) -> Option<TickSummary> {
        let mut s = self.samples.clone();
        s.sort_unstable();
        let last = s.len().checked_sub(1)?;
        // Nearest-rank percentile.
        let at = |p: usize| s[(s.len() * p).div_ceil(100).saturating_sub(1)];
        Some(TickSummary {
            p50: at(50),
            p95: at(95),
            p99: at(99),
            max: s[last],
            over_budget: s.iter().filter(|d| **d > budget).count(),
            ticks: s.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_and_window() {
        let ms = Duration::from_millis;
        let mut h = TickHistory::new(100);
        assert!(h.summary(ms(50)).is_none());
        for i in 1..=200 {
            h.record(ms(i));
        }
        let s = h.summary(ms(150)).unwrap();
        assert_eq!((s.p50, s.p95, s.p99, s.max), (ms(150), ms(195), ms(199), ms(200)));
        assert_eq!((s.over_budget, s.ticks), (50, 100));
    }
}
