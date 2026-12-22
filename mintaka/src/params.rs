use crate::utils::depth::Depth;
use rusty_renju::notation::score::Score;

macro_rules! parse_int {
    ($name:literal,$t:ty,$default:expr) => {
        match option_env!($name) {
            Some(value) => match i64::from_str_radix(value, 10) {
                Ok(value) => value as $t,
                Err(_) => $default,
            },
            None => $default,
        }
    };
}

macro_rules! depth_raw {
    ($name:literal, $default:expr) => {
        Depth::from_value(parse_int!($name, i32, $default))
    };
}

pub const ASPIRATION_DELTA_BASE: i32 = parse_int!("aspiration_delta_base", i32, 64);
pub const ASPIRATION_DELTA_DIV: i32 = parse_int!("aspiration_delta_div", i32, 8192);

pub const SINGULAR_MIN_DEPTH: Depth = depth_raw!("singular_min_depth", 6912);
pub const SINGULAR_MARGIN: i32 = parse_int!("singular_margin", i32, 2);
pub const SINGULAR_PROBE_FACTOR: Depth = depth_raw!("singular_probe_factor", 480);
pub const SINGULAR_EXTENSION: Depth = depth_raw!("singular_extension", 960);
pub const THREE_EXTENSION: Depth = depth_raw!("three_extension", 896);

pub const LMR_BASE: Depth = depth_raw!("lmr_base", 512);
pub const LMR_DIV: i32 = parse_int!("lmr_div", i32, 1843);
pub const LMR_NODE: Depth = depth_raw!("lmr_node", 960);
pub const LMR_HISTORY: Depth = depth_raw!("lmr_history", 832);
pub const LMR_TACTICAL: Depth = depth_raw!("lmr_tactical", 960);

pub const LMP_BASE: usize = parse_int!("lmp_base", usize, 2);
pub const LMP_DIV_IMPROVING: i32 = parse_int!("lmp_div_improving", i32, 1024);
pub const LMP_DIV_NON_IMPROVING: i32 = parse_int!("lmp_div_non_improving", i32, 2048);

pub const FP_BASE: i32 = parse_int!("fp_base", i32, 100);
pub const FP_MUL: i32 = parse_int!("fp_mul", i32, 32);

pub const RFP_MAX_DEPTH: Depth = depth_raw!("rfp_max_depth", 8192);
pub const RFP_BASE: i32 = parse_int!("rfp_base", i32, 48);
pub const RFP_MUL: i32 = parse_int!("rfp_mul", i32, 64);
pub const RFP_CUT_MARGIN: i32 = parse_int!("rfp_cut_margin", i32, 192);
pub const RFP_IMPROVING: i32 = parse_int!("rfp_improving", i32, 32);

pub const RAZORING_MAX_DEPTH_LEFT: Depth = depth_raw!("razoring_max_depth", 2048);
pub const RAZORING_MARGIN: [Score; 5] =
    [
        Score::from_i32(parse_int!("razoring_margin_0", i32, 200)),
        Score::from_i32(parse_int!("razoring_margin_1", i32, 320)),
        Score::from_i32(parse_int!("razoring_margin_2", i32, 480)),
        Score::from_i32(parse_int!("razoring_margin_3", i32, 710)),
        Score::from_i32(parse_int!("razoring_margin_4", i32, 1000)),
    ];

pub const HT_QUIET_BONUS_MUL: i32 = parse_int!("ht_quiet_bonus_mul", i32, 16);
pub const HT_TACTICAL_BONUS_MUL: i32 = parse_int!("ht_tactical_bonus_mul", i32, 16);
pub const HT_AGEING_MUL: f64 = parse_int!("ht_ageing_mul", i32, 750) as f64 / 1000.0;
