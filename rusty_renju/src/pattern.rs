use crate::bitfield::Bitfield;
use crate::board::DeltaCache;
use crate::notation::color::{AlignedColorContainer, Color, ColorContainer};
use crate::notation::direction::{Direction, DirectionContainer};
use crate::notation::pos::{MaybePos, Pos};
use crate::notation::rule::{ForbiddenKind, RuleKind};
use crate::pattern_index::{PatternIndex, SlicePatterns};
use crate::slice::Slice;
use crate::slice_pattern::SlicePattern;
use crate::utils::empty::Empty;
use crate::{assert_struct_sizes, repeat, slice_statics, step_idx};
use std::ops::Deref;

pub const NONE: u8                      = 0b0000_0000;
pub const ALL: u8                       = 0b1111_1111;

pub const CLOSED_FOURS: u8              = 0b1100_0000;
pub const CLOSED_FOUR_SINGLE: u8        = 0b1000_0000;
pub const OPEN_FOUR: u8                 = 0b0010_0000;
pub const ANY_FOUR: u8                  = 0b1110_0000;

pub const OPEN_THREE: u8                = 0b0001_0000;

pub const CLOSE_THREE: u8               = 0b0000_1000;
pub const POTENTIAL_THREE :u8           = 0b0000_0100;
pub const POTENTIAL_FOUR :u8            = 0b0000_0010;

pub const FIVE: u8                      = 0b0000_0001;

pub const LOWER_THREAT: u8              = ANY_FOUR | OPEN_THREE;
pub const POTENTIAL: u8                 = POTENTIAL_THREE | POTENTIAL_FOUR;

pub const PATTERN_SIZE: usize = 256;

#[derive(Debug, Copy, Clone, Default)]
#[repr(transparent)]
pub struct Pattern(DirectionContainer<u8>);

assert_struct_sizes!(Pattern, size=4, align=1);

impl From<Pattern> for u32 {
    fn from(value: Pattern) -> Self {
        u32::from_ne_bytes(value.0.into())
    }
}

impl From<u32> for Pattern {
    fn from(value: u32) -> Self {
        Self(value.to_ne_bytes().into())
    }
}

impl Deref for Pattern {
    type Target = DirectionContainer<u8>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Pattern {
    pub fn is_empty(&self) -> bool {
        u32::from(*self) == 0
    }

    pub fn has<const MASK: u8>(&self) -> bool {
        self.apply_mask(repeat!(MASK, x4 u32)) != 0
    }

    pub fn has_at<const MASK: u8>(&self, direction: Direction) -> bool {
        self.apply_mask((MASK as u32) << (direction as usize * 8)) != 0
    }

    pub fn count<const MASK: u8>(&self) -> u32 {
        self.apply_mask(repeat!(MASK, x4 u32)).count_ones()
    }

    pub fn has_open_three_at(&self, direction: Direction) -> bool {
        self.has_at::<OPEN_THREE>(direction)
    }

    pub fn is_tactical(&self) -> bool {
        self.has::<{ LOWER_THREAT }>()
    }

    pub fn has_closed_four(&self) -> bool {
        self.has::<CLOSED_FOUR_SINGLE>()
    }

    pub fn has_open_three(&self) -> bool {
        self.has::<OPEN_THREE>()
    }

    pub fn has_close_three(&self) -> bool {
        self.has::<CLOSE_THREE>()
    }

    pub fn has_five(&self) -> bool {
        self.has::<FIVE>()
    }

    pub fn has_any_four(&self) -> bool {
        self.has::<ANY_FOUR>()
    }

    pub fn has_open_four(&self) -> bool {
        self.has::<OPEN_FOUR>()
    }

    pub fn has_potential_four(&self) -> bool {
        self.has::<{ POTENTIAL_FOUR }>()
    }

    pub fn has_open_threes(&self) -> bool {
        self.count_open_three() > 1
    }

    pub fn has_any_fours(&self) -> bool {
        self.count_any_four() > 1
    }

    pub fn has_fork_four<const R: RuleKind>(&self, color: Color) -> bool {
        (!(R == RuleKind::Renju && color == Color::Black) && self.has_any_fours())
            || self.has_open_four()
    }

    pub fn count_open_three(&self) -> u32 {
        self.count::<OPEN_THREE>()
    }

    pub fn count_close_three(&self) -> u32 {
        self.count::<CLOSE_THREE>()
    }

    pub fn count_closed_four(&self) -> u32 {
        self.count::<CLOSED_FOURS>()
    }

    pub fn count_open_four(&self) -> u32 {
        self.count::<OPEN_FOUR>()
    }

    pub fn count_any_four(&self) -> u32 {
        self.count::<ANY_FOUR>()
    }

    pub fn count_potential_three(&self) -> u32 {
        self.count::<POTENTIAL_THREE>()
    }

    pub fn count_potential_four(&self) -> u32 {
        self.count::<POTENTIAL_FOUR>()
    }

    pub fn count_five(&self) -> u32 {
        self.count::<FIVE>()
    }

    pub fn iter_three_directions(&self) -> impl Iterator<Item=Direction> + '_ {
        DirectionIterator { packed_unit: self.apply_mask(repeat!(OPEN_THREE, x4 u32)) }
    }

    pub fn iter_closed_four_directions(&self) -> impl Iterator<Item=Direction> + '_ {
        DirectionIterator { packed_unit: self.apply_mask(repeat!(CLOSED_FOUR_SINGLE, x4 u32)) }
    }

    pub fn iter_potential_four_directions(&self) -> impl Iterator<Item=Direction> + '_ {
        DirectionIterator { packed_unit: self.apply_mask(repeat!(POTENTIAL_FOUR, x4 u32)) }
    }

    fn is_forbidden_unchecked(&self) -> bool {
        !self.has_five() && (self.has_any_fours() || self.has_open_threes())
    }

    fn apply_mask(&self, mask: u32) -> u32 {
        u32::from(*self) & mask
    }

    pub fn threat(&self) -> ThreatKind {
        ThreatKind::from_counts(
            self.has_five(), self.has_open_four(), self.count_closed_four(), self.count_open_three(),
        )
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ThreatKind {
    Quiet,
    OpenThree,
    DoubleThree,
    ClosedFour,
    ThreeFour,
    ForkFour,
    Five,
}

impl ThreatKind {
    pub const ALL: [Self; 7] = [
        Self::Quiet, Self::OpenThree, Self::DoubleThree, Self::ClosedFour,
        Self::ThreeFour, Self::ForkFour, Self::Five,
    ];

    pub const fn from_counts(five: bool, open_four: bool, closed_fours: u32, open_threes: u32) -> Self {
        if five {
            Self::Five
        } else if open_four || closed_fours > 1 {
            Self::ForkFour
        } else {
            match (closed_fours, open_threes) {
                (0, 0) => Self::Quiet,
                (0, 1) => Self::OpenThree,
                (0, _) => Self::DoubleThree,
                (_, 0) => Self::ClosedFour,
                _ => Self::ThreeFour,
            }
        }
    }
}

#[derive(Debug, Copy, Clone)]
pub struct Patterns<const R: RuleKind> {
    pub field: AlignedColorContainer<[Pattern; PATTERN_SIZE]>,
    pub indexes: ColorContainer<PatternIndex>,
    pub slices: ColorContainer<SlicePatterns>,
    pub five_pos: ColorContainer<[MaybePos; 2]>,
    pub candidate_overline_field: Bitfield,
    pub candidate_forbidden_field: Bitfield,
    pub forbidden_field: Bitfield,
}

impl<const R: RuleKind> Empty for Patterns<R> {
    fn empty() -> Self {
        Self {
            field: unsafe { std::mem::zeroed() },
            indexes: ColorContainer::splat(PatternIndex::EMPTY),
            slices: ColorContainer::splat(SlicePatterns::EMPTY),
            five_pos: ColorContainer::splat([MaybePos::NONE, MaybePos::NONE]),
            candidate_overline_field: Bitfield::ZERO_FILLED,
            candidate_forbidden_field: Bitfield::ZERO_FILLED,
            forbidden_field: Bitfield::ZERO_FILLED,
        }
    }
}

impl<const R: RuleKind> Patterns<R> {
    #[inline(always)]
    pub fn is_forbidden(&self, pos: Pos) -> bool {
        R == RuleKind::Renju && self.forbidden_field.is_hot(pos)
    }

    pub fn forbidden_kind(&self, pos: Pos) -> Option<ForbiddenKind> {
        self.is_forbidden(pos).then(|| {
            if self.candidate_overline_field.is_hot(pos) {
                ForbiddenKind::Overline
            } else if self.field[Color::Black][pos.idx_usize()].has_any_fours() {
                ForbiddenKind::DoubleFour
            } else {
                ForbiddenKind::DoubleThree
            }
        })
    }

    pub fn fork_four_field(&self, color: Color) -> Bitfield {
        if R == RuleKind::Renju && color == Color::Black {
            self.indexes[color].open_fours
        } else {
            self.indexes[color].open_fours | self.indexes[color].double_fours
        }
    }

    pub fn effective_fork_four_field(&self, color: Color) -> Bitfield {
        if R == RuleKind::Renju && color == Color::Black {
            self.indexes[color].open_fours & !self.forbidden_field
        } else {
            self.indexes[color].open_fours | self.indexes[color].double_fours
        }
    }

    pub fn effective_fork_three_four_field(&self, color: Color) -> Bitfield {
        let mut field = self.indexes[color].closed_fours & self.indexes[color].open_threes;

        if color == Color::Black {
            field &= !self.forbidden_field;
        }

        field
    }

    #[inline(never)] // reduce I-cache pressure
    pub fn update_pattern_with_slice<const C: Color, const D: Direction>(
        &mut self, slice: &mut Slice, positions: &mut Bitfield,
    ) -> u16 {
        self.update_overline_field::<C, D>(slice);

        let slice_pattern = slice.calculate_slice_pattern::<R, C>();

        match (slice.pattern_bitmap[C] == 0, slice_pattern.is_empty()) {
            (false, true) => self.clear_pattern_with_slice::<C, D>(slice, positions),
            (_, false) => {
                let old_slice_pattern = self.slices[C].get::<D>(slice.idx);
                let changed_bitmask = old_slice_pattern.changed_pattern_bitmap(slice_pattern);

                self.record_fives::<C, D>(slice, slice_pattern);
                self.apply_slice_pattern::<C, D>(
                    slice, slice_pattern, slice_pattern.pattern_bitmap(), changed_bitmask, positions,
                );

                changed_bitmask
            },
            _ => 0
        }
    }

    fn record_fives<const C: Color, const D: Direction>(&mut self, slice: &Slice, slice_pattern: SlicePattern) {
        let mut five_bitmask = slice_pattern.patterns & repeat!(FIVE, x16 u128);
        while let Some(slice_idx) = five_bitmask.lowest_one() {
            five_bitmask &= !(0b1 << slice_idx);
            let pos = Pos::from_index(step_idx!(D, slice.start_pos.idx(), (slice_idx / 8) as u8));

            if self.five_pos[C][0] == pos.into() {
                continue;
            }

            self.five_pos[C][1] = self.five_pos[C][0];
            self.five_pos[C][0] = pos.into();
        }
    }

    #[inline(always)]
    pub fn restore_pattern_with_slice<const C: Color, const D: Direction>(
        &mut self, slice: &mut Slice, cache: &DeltaCache,
    ) {
        if cache.artifact.directions[C][D] != 0 {
            self.apply_slice_pattern::<C, D>(
                slice,
                cache.slices[C][D],
                cache.bitmaps[C][D],
                cache.artifact.directions[C][D],
                (),
            );
        }
    }

    #[inline(always)]
    fn apply_slice_pattern<const C: Color, const D: Direction>(
        &mut self, slice: &mut Slice, slice_pattern: SlicePattern,
        pattern_bitmap: u16, changed_bitmask: u16, mut update: impl PatternUpdate,
    ) {
        slice.pattern_bitmap[C] = pattern_bitmap;
        self.slices[C].set::<D>(slice.idx, slice_pattern);

        let slice_patterns = slice_pattern.patterns.to_le_bytes();

        let start_idx = slice.start_pos.idx_usize();
        let mut update_bitmask = changed_bitmask;
        while let Some(slice_idx) = update_bitmask.lowest_one() {
            update_bitmask &= update_bitmask - 1;

            let board_idx = step_idx!(D, start_idx, slice_idx as usize);
            let next = slice_patterns[slice_idx as usize];
            let previous = std::mem::replace(&mut self.field[C][board_idx].0[D], next);

            update.record_position::<R, C>(self, board_idx, previous ^ next);
        }
    }

    #[inline(never)]
    pub fn clear_pattern_with_slice<const C: Color, const D: Direction>(
        &mut self, slice: &mut Slice, positions: &mut Bitfield,
    ) -> u16 {
        let changed = slice.pattern_bitmap[C];
        self.apply_slice_pattern::<C, D>(slice, SlicePattern::EMPTY, 0, changed, positions);
        changed
    }

    #[inline(always)]
    fn update_overline_field<const C: Color, const D: Direction>(&mut self, slice: &mut Slice) {
        if C == Color::Black && R == RuleKind::Renju {
            let mut overline_bitmask = slice_statics::match_overline_positions(slice.stones[Color::Black], slice.blocks::<C>());
            while let Some(slice_idx) = overline_bitmask.lowest_one() {
                overline_bitmask &= overline_bitmask - 1;

                let board_idx = step_idx!(D, slice.start_pos.idx_usize(), slice_idx as usize);

                self.candidate_overline_field.set_idx(board_idx);
                self.candidate_forbidden_field.set_idx(board_idx);
            }
        }
    }
}

pub const fn shade_potential_four(unit: u8) -> u8 {
    if unit == POTENTIAL_FOUR {
        unit
    } else {
        unit & !POTENTIAL_FOUR
    }
}

trait PatternUpdate {
    #[inline(always)]
    fn record_position<const R: RuleKind, const C: Color>(
        &mut self, _: &mut Patterns<R>, _: usize, _: u8,
    ) {}
}

impl PatternUpdate for () {}

impl PatternUpdate for &mut Bitfield {
    #[inline(always)]
    fn record_position<const R: RuleKind, const C: Color>(
        &mut self, patterns: &mut Patterns<R>, idx: usize, changed: u8,
    ) {
        self.set_idx(idx);

        if (changed & !POTENTIAL) == 0 {
            return
        }

        let pattern = patterns.field[C][idx];

        patterns.indexes[C].update_position(idx, changed, pattern);

        if C == Color::Black && R == RuleKind::Renju && pattern.is_forbidden_unchecked() {
            patterns.candidate_forbidden_field.set_idx(idx);
        }
    }
}

struct DirectionIterator {
    packed_unit: u32
}

impl Iterator for DirectionIterator {
    type Item = Direction;

    fn next(&mut self) -> Option<Self::Item> {
        let tails = self.packed_unit.lowest_one()?;
        self.packed_unit &= self.packed_unit - 1;

        Some(Direction::from(tails as u8 / 8))
    }
}
