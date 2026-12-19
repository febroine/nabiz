pub mod cpu;
pub mod cputemp;
pub mod disk;
pub mod gpu;
pub mod mem;
pub mod net;

use std::collections::VecDeque;

/// Result of one sampling tick. Values that couldn't be read are `None`.
#[derive(Default, Clone)]
pub struct Snapshot {
    pub cpu: Option<f32>,
    pub cpu_temp: Option<f32>,
    pub gpu: Option<f32>,
    pub gpu_temp: Option<f32>,
    pub vram: Option<(u64, u64)>,
    pub ssd_temp: Option<f32>,
    pub ram_pct: Option<f32>,
    pub ram_used: u64,
    pub ram_total: u64,
    /// bytes/second
    pub down: Option<f64>,
    pub up: Option<f64>,
}

pub const HISTORY: usize = 60;

/// The last 60 samples, for the sparklines and the hover card.
#[derive(Default)]
pub struct History {
    pub cpu: VecDeque<f32>,
    pub gpu: VecDeque<f32>,
    pub ram: VecDeque<f32>,
    pub ssd: VecDeque<f32>,
    pub down: VecDeque<f32>,
    pub up: VecDeque<f32>,
}

/// A missing reading repeats the previous value instead of drawing a fake drop to zero.
fn push(q: &mut VecDeque<f32>, v: Option<f32>) {
    let Some(v) = v.or_else(|| q.back().copied()) else { return };
    if q.len() == HISTORY {
        q.pop_front();
    }
    q.push_back(v);
}

impl History {
    /// Every sensor counts as sampled this tick (tests).
    #[cfg(test)]
    pub fn push(&mut self, s: &Snapshot) {
        self.push_sampled(s, true, true);
    }

    /// `gpu_sampled` / `ssd_sampled`: whether that sensor was read this tick at all. A sensor that
    /// was skipped on purpose (hidden and no card open) has its history cleared rather than padded
    /// with its last value, so the graph never shows minutes of a made-up constant; when sampling
    /// resumes, a fresh graph starts.
    pub fn push_sampled(&mut self, s: &Snapshot, gpu_sampled: bool, ssd_sampled: bool) {
        push(&mut self.cpu, s.cpu);
        if gpu_sampled {
            push(&mut self.gpu, s.gpu);
        } else {
            self.gpu.clear();
        }
        push(&mut self.ram, s.ram_pct);
        if ssd_sampled {
            push(&mut self.ssd, s.ssd_temp);
        } else {
            self.ssd.clear();
        }
        push(&mut self.down, s.down.map(|v| v as f32));
        push(&mut self.up, s.up.map(|v| v as f32));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_reading_repeats_last_value() {
        let mut h = History::default();
        h.push(&Snapshot { gpu: Some(40.0), ..Default::default() });
        h.push(&Snapshot::default());
        assert_eq!(h.gpu, [40.0, 40.0]);
    }

    #[test]
    fn unsampled_sensor_is_cleared_not_padded() {
        let mut h = History::default();
        let s = Snapshot { gpu: Some(40.0), ssd_temp: Some(35.0), cpu: Some(10.0), ..Default::default() };
        h.push(&s);
        h.push_sampled(&Snapshot { cpu: Some(12.0), ..Default::default() }, false, false);
        assert!(h.gpu.is_empty() && h.ssd.is_empty());
        assert_eq!(h.cpu, [10.0, 12.0]);
        // Resuming starts a fresh graph from the new reading only.
        h.push_sampled(&Snapshot { gpu: Some(70.0), ..Default::default() }, true, false);
        assert_eq!(h.gpu, [70.0]);
        assert!(h.ssd.is_empty());
    }
}
