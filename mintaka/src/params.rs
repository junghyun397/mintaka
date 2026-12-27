use crate::utils::depth::Depth;

macro_rules! parse_int {
    ($name:literal, $t:ty, $default:expr) => {
        match option_env!($name) {
            Some(value) => match i64::from_str_radix(value, 10) {
                Ok(value) => value as $t,
                Err(_) => $default,
            },
            None => $default,
        }
    };
}

macro_rules! depth_param {
    ($name:literal, $plies:literal $(/ $divisor:literal)?) => {
        Depth::from_value(parse_int!($name, i32, $plies * Depth::SCALE $(/ $divisor)?))
    };
}

pub const ASPIRATION_MIN_DEPTH: Depth = depth_param!("aspiration_min_depth", 5);
pub const ASPIRATION_DELTA_BASE: i32 = parse_int!("aspiration_delta_base", i32, 64);
pub const ASPIRATION_DELTA_DIV: i32 = parse_int!("aspiration_delta_div", i32, 8192);

pub const IIR_MIN_DEPTH: Depth = depth_param!("iir_min_depth", 5);

pub const ORDERING_UNIT: i32 = 96;
pub const KILLER_BONUS: i16 = 64;

pub const HISTORY_RANGE: i32 = 1 << 14;
pub const HT_BONUS_MUL: i32 = parse_int!("ht_bonus_mul", i32, 16);
pub const HT_AGEING_MUL: f64 = parse_int!("ht_ageing_mul", i32, 750) as f64 / 1000.0;

pub const SINGULAR_MIN_DEPTH: Depth = depth_param!("singular_min_depth", 27 / 4);
pub const SINGULAR_TT_DEPTH_MARGIN: Depth = depth_param!("singular_tt_depth_margin", 2);
pub const SINGULAR_MARGIN: i32 = parse_int!("singular_margin", i32, 2);
pub const SINGULAR_PROBE_FACTOR: Depth = depth_param!("singular_probe_factor", 15 / 32);
pub const SINGULAR_EXTENSION: Depth = depth_param!("singular_extension", 15 / 16);
pub const THREE_EXTENSION: Depth = depth_param!("three_extension", 7 / 8);

pub const LMR_BASE: Depth = depth_param!("lmr_base", 1 / 2);
pub const LMR_DIV: f64 = parse_int!("lmr_div", i32, 9 * Depth::SCALE / 5) as f64 / Depth::SCALE as f64;
pub const LMR_STEP: Depth = depth_param!("lmr_step", 7 / 8);
pub const LMR_BAD_HISTORY: i16 = parse_int!("lmr_bad_history", i16, (-HISTORY_RANGE / 4) as i16);

pub const LMP_GAP: i32 = parse_int!("lmp_gap", i32, 2 * ORDERING_UNIT);

pub const FP_BASE: i32 = parse_int!("fp_base", i32, 100);
pub const FP_MUL: i32 = parse_int!("fp_mul", i32, 32);

pub const RFP_MAX_DEPTH: Depth = depth_param!("rfp_max_depth", 8);
pub const RFP_BASE: i32 = parse_int!("rfp_base", i32, 48);
pub const RFP_MUL: i32 = parse_int!("rfp_mul", i32, 64);
pub const RFP_CUT_DEPTH: Depth = depth_param!("rfp_cut_depth", 3);

pub const RAZORING_MAX_DEPTH: Depth = depth_param!("razoring_max_depth", 2);
pub const RAZORING_MUL: i32 = parse_int!("razoring_mul", i32, 160);
