use crate::params;
use crate::utils::depth;
use crate::utils::depth::Depth;

const MAX_DEPTH: i32 = 63;
const PLY_RESOLUTION: i32 = 16;
const DEPTH_STEP: i32 = Depth::SCALE / PLY_RESOLUTION;
const DEPTH_STEPS: usize = (MAX_DEPTH * PLY_RESOLUTION) as usize;

const LOG_SCALE: i64 = 1 << 16;
const REDUCTION_DIVISOR: i64 = LOG_SCALE * LOG_SCALE / Depth::SCALE as i64;

pub struct LmrTable {
    workers: u32,
    depth_logs: [i32; DEPTH_STEPS + 1],
    move_factors: [i32; depth::MAX_PLY_SLOTS],
}

impl LmrTable {
    const MAX_WORKERS: u32 = 16;

    pub fn build(workers: u32) -> Self {
        let workers = workers.min(Self::MAX_WORKERS);
        let worker_factor = 1.0 + f64::from(workers) / 100.0;
        let lmr_div = f64::from(params::LMR_DIV) / f64::from(Depth::SCALE) * worker_factor;

        let depth_logs = std::array::from_fn(|i| {
            let depth = i as f64 / f64::from(PLY_RESOLUTION);
            (depth.max(1.0).ln() * LOG_SCALE as f64).round() as i32
        });

        let move_factors = std::array::from_fn(|n| {
            ((n.max(1) as f64).ln() / lmr_div * LOG_SCALE as f64).round() as i32
        });

        Self { workers, depth_logs, move_factors }
    }

    pub fn require_rebuild(&self, workers: u32) -> bool {
        self.workers != workers.min(Self::MAX_WORKERS)
    }

    #[inline]
    pub fn lookup(&self, depth_left: Depth, move_number: usize) -> Depth {
        let depth = depth_left.clamp(Depth::UNIT, Depth::from_i32(MAX_DEPTH)).value();
        let index = ((depth + DEPTH_STEP / 2) / DEPTH_STEP) as usize;

        let depth_log = self.depth_logs[index];
        let factor = self.move_factors[move_number.min(depth::MAX_PLY)];
        let reduction = i64::from(depth_log) * i64::from(factor) / REDUCTION_DIVISOR;

        params::LMR_BASE + Depth::from_value(reduction as i32)
    }
}
