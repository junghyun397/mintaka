use super::embedding::{Embedding, FeatureSum, LocalFeature, SliceKey};
use super::model::ACTIVATION_MAX;
use super::segment::Segments;
use rusty_renju::bitfield::Bitfield;
use rusty_renju::board::Board;
use rusty_renju::notation::direction::{Direction, DirectionContainer};
use rusty_renju::notation::pos::{BOARD_SIZE, MaybePos, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::slice::{DIAGONAL_SLICE_AMOUNT, Slice, Slices};
use std::simd::Simd;
use std::simd::cmp::SimdOrd;
use std::simd::num::{SimdInt, SimdUint};

#[derive(Clone, Copy, PartialEq, Eq)]
struct PaddedSlice(u64);

impl PaddedSlice {
    const ZERO: Self = Self(0);

    fn from_slice(slice: &Slice) -> Self {
        let inverted = u64::from(!slice.key);
        Self(!(inverted << (2 * SliceKey::RADIUS)))
    }

    fn window(self, center: u32) -> SliceKey {
        let code = self.0 >> (2 * center);
        SliceKey::from_window(code)
    }

    fn reach(self, previous: Self, length: u8) -> (u32, u32) {
        let changed = self.0 ^ previous.0;

        (
            (changed.trailing_zeros() / 2).saturating_sub(SliceKey::LENGTH - 1),
            (u64::BITS - changed.leading_zeros()).div_ceil(2).min(length as u32)
        )
    }
}

#[derive(Clone)]
pub struct Accumulator {
    embedding: &'static Embedding,
    padded_slices: DirectionContainer<[PaddedSlice; DIAGONAL_SLICE_AMOUNT]>,
    slice_features: [FeatureSum; BOARD_SIZE],
    pattern_features: [FeatureSum; BOARD_SIZE],
    pub local_features: [LocalFeature; BOARD_SIZE],
    pub global_sum: FeatureSum,
    pub segments: Segments,
    dirty: DirtyPositions,
    pending_move: MaybePos,
    dirty_before_move: DirtyPositions,
}

#[derive(Clone, Copy)]
struct DirtyPositions {
    stones: Bitfield,
    patterns: Bitfield,
}

impl DirtyPositions {
    const ALL: Self = Self { stones: Bitfield::LEGAL_MASK, patterns: Bitfield::LEGAL_MASK };
    const EMPTY: Self = Self { stones: Bitfield::ZERO_FILLED, patterns: Bitfield::ZERO_FILLED };

    fn add(&mut self, pos: Pos, patterns: Bitfield) {
        self.stones.set(pos);
        self.patterns |= patterns;
    }
}

impl Accumulator {
    pub fn new(embedding: &'static Embedding) -> Self {
        Self {
            embedding,
            padded_slices: DirectionContainer::splat([PaddedSlice::ZERO; DIAGONAL_SLICE_AMOUNT]),
            slice_features: [FeatureSum::from_array(embedding.bias); BOARD_SIZE],
            pattern_features: [Simd::splat(0); BOARD_SIZE],
            local_features: [Simd::splat(0); BOARD_SIZE],
            global_sum: Simd::splat(0),
            segments: Segments::EMPTY,
            dirty: DirtyPositions::ALL,
            pending_move: MaybePos::NONE,
            dirty_before_move: DirtyPositions::EMPTY,
        }
    }

    pub fn play(&mut self, pos: Pos, patterns: Bitfield) {
        self.dirty_before_move = self.dirty;
        self.pending_move = pos.into();
        self.dirty.add(pos, patterns);
    }

    pub fn undo(&mut self, pos: Pos, patterns: Bitfield) {
        if self.pending_move.ok() == Some(pos) {
            self.dirty = self.dirty_before_move;
        } else {
            self.dirty.add(pos, patterns);
        }

        self.pending_move = MaybePos::NONE;
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = DirtyPositions::EMPTY;
        self.pending_move = MaybePos::NONE;
    }

    pub fn refresh<const R: RuleKind>(&mut self, board: &Board<R>) {
        let changed_patterns = self.dirty.patterns;
        let changed_slices = self.update_slices(&board.slices);

        self.update_patterns(board, changed_patterns);
        self.update_features(changed_slices | changed_patterns);

        self.clear_dirty();
    }

    fn update_patterns<const R: RuleKind>(&mut self, board: &Board<R>, changed: Bitfield) {
        for pos in changed.iter_hot_pos() {
            let idx = pos.idx_usize();
            self.pattern_features[idx] = self.embedding.tactical(board, pos);
        }
    }

    fn update_slices(&mut self, slices: &Slices) -> Bitfield {
        let stones = self.dirty.stones;
        let mut changed = Bitfield::ZERO_FILLED;

        for pos in stones.iter_hot_pos() {
            self.update_slice::<{ Direction::Horizontal }>(&slices.horizontal_slices[pos.row_usize()], &mut changed);
            self.update_slice::<{ Direction::Vertical }>(&slices.vertical_slices[pos.col_usize()], &mut changed);

            if let Some(slice) = slices.ascending_slice(pos) {
                self.update_slice::<{ Direction::Ascending }>(slice, &mut changed);
            }
            if let Some(slice) = slices.descending_slice(pos) {
                self.update_slice::<{ Direction::Descending }>(slice, &mut changed);
            }
        }

        changed
    }

    fn update_slice<const D: Direction>(&mut self, slice: &Slice, changed: &mut Bitfield) {
        let cached = &mut self.padded_slices[D][slice.idx as usize];
        let current = PaddedSlice::from_slice(slice);
        if *cached == current {
            return;
        }

        let previous = std::mem::replace(cached, current);
        let (start, end) = current.reach(previous, slice.length);
        for center in start .. end {
            let pos = slice.start_pos.directional_offset_unchecked(D, center as isize);
            let (delta, shape) = self.embedding.slice_delta::<D>(previous.window(center), current.window(center));

            self.slice_features[pos.idx_usize()] += delta;
            self.segments.shapes[D][pos.idx_usize()] = shape;
            changed.set(pos);
        }
    }

    fn update_features(&mut self, changed: Bitfield) {
        for pos in changed.iter_hot_pos() {
            let idx = pos.idx_usize();
            let sum = self.slice_features[idx] + self.pattern_features[idx];
            let active = sum.simd_clamp(FeatureSum::splat(0), FeatureSum::splat(ACTIVATION_MAX as i16));
            let delta = active - self.local_features[idx].cast::<i16>();

            self.local_features[idx] = active.cast();
            self.global_sum += delta;
            self.segments.messages[idx] = self.embedding.project(self.local_features[idx]);
        }
    }
}
