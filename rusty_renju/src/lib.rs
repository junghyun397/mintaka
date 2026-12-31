#![feature(min_adt_const_params)]
#![feature(portable_simd)]
extern crate core;

pub mod board;
pub mod board_io;
pub mod slice;
pub mod notation;
pub mod utils;
pub mod opening;
pub mod pattern;
pub mod slice_pattern;
pub mod board_iter;
pub mod bitfield;
pub mod history;
pub mod game_state;
pub mod win_rate;
pub mod board_utils;
pub mod pattern_index;
pub mod hash_key;
mod hash_table;
pub mod slice_statics;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
