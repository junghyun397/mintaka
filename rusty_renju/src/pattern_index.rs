use crate::bitfield::Bitfield;
use crate::notation::direction::Direction;
use crate::notation::pos;
use crate::pattern::Pattern;
use crate::slice_pattern::SlicePattern;
use crate::utils::empty::Empty;
use crate::{pattern, slice};

#[derive(Debug, Copy, Clone)]
#[repr(align(32))]
pub struct PatternIndex {
    pub open_threes: Bitfield,
    pub close_threes: Bitfield,
    pub closed_fours: Bitfield,
    pub open_fours: Bitfield,
    pub double_fours: Bitfield,
}

impl PatternIndex {
    pub const EMPTY: Self = Self {
        open_threes: Bitfield::ZERO_FILLED,
        close_threes: Bitfield::ZERO_FILLED,
        closed_fours: Bitfield::ZERO_FILLED,
        open_fours: Bitfield::ZERO_FILLED,
        double_fours: Bitfield::ZERO_FILLED,
    };

    #[inline(always)]
    pub fn fours(&self) -> Bitfield {
        self.closed_fours | self.open_fours
    }

    #[inline(always)]
    pub fn has_any_four(&self) -> bool {
        !self.fours().is_empty()
    }

    #[inline(always)]
    pub(crate) fn update_position(&mut self, idx: usize, changed: u8, pattern: Pattern) {
        if changed & pattern::OPEN_THREE != 0 {
            self.open_threes.set_bit_idx(idx, pattern.has_open_three());
        }

        if changed & pattern::CLOSE_THREE != 0 {
            self.close_threes.set_bit_idx(idx, pattern.has_close_three());
        }

        if changed & pattern::ANY_FOUR != 0 {
            self.closed_fours.set_bit_idx(idx, pattern.has_closed_four());
            self.open_fours.set_bit_idx(idx, pattern.has_open_four());
            self.double_fours.set_bit_idx(idx, pattern.has_any_fours());
        }
    }
}

impl Empty for PatternIndex {
    fn empty() -> Self {
        Self::EMPTY
    }
}

#[derive(Debug, Copy, Clone)]
pub struct SlicePatterns([SlicePattern; slice::TOTAL_SLICE_AMOUNT]);

impl SlicePatterns {
    pub const EMPTY: Self = Self([SlicePattern::EMPTY; slice::TOTAL_SLICE_AMOUNT]);

    #[inline(always)]
    pub fn get<const D: Direction>(&self, slice_idx: u8) -> SlicePattern {
        self.0[Self::local_slice_idx::<D>(slice_idx as usize)]
    }

    #[inline(always)]
    pub fn set<const D: Direction>(&mut self, slice_idx: u8, pattern: SlicePattern) {
        self.0[Self::local_slice_idx::<D>(slice_idx as usize)] = pattern;
    }

    #[inline(always)]
    fn local_slice_idx<const D: Direction>(slice_idx: usize) -> usize {
        (match D {
            Direction::Horizontal => 0,
            Direction::Vertical => pos::U_BOARD_WIDTH,
            Direction::Ascending => pos::U_BOARD_WIDTH * 2,
            Direction::Descending => pos::U_BOARD_WIDTH * 2 + slice::DIAGONAL_SLICE_AMOUNT,
        }) + slice_idx
    }
}
