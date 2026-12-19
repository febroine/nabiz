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

fn push(q: &mut VecDeque<f32>, v: f32) {
    if q.len() == HISTORY {
        q.pop_front();
    }
    q.push_back(v);
}

impl History {
    pub fn push(&mut self, s: &Snapshot) {
        push(&mut self.cpu, s.cpu.unwrap_or(0.0));
        push(&mut self.gpu, s.gpu.unwrap_or(0.0));
        push(&mut self.ram, s.ram_pct.unwrap_or(0.0));
        push(&mut self.ssd, s.ssd_temp.unwrap_or(0.0));
        push(&mut self.down, s.down.unwrap_or(0.0) as f32);
        push(&mut self.up, s.up.unwrap_or(0.0) as f32);
    }
}
