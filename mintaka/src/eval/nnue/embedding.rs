use super::intrinsics::{self, ProjectionWeights};
use super::model::{EMBEDDING_SIZE, WEIGHT_SCALE};
use super::segment::{SEGMENT_SIZE, SegmentFeature};
use crate::eval::pattern_encode::shade_potential_four;
use rusty_renju::board::Board;
use rusty_renju::const_for;
use rusty_renju::notation::color::Color;
use rusty_renju::notation::direction::{Direction, DirectionContainer, DirectionKind};
use rusty_renju::notation::pos::Pos;
use rusty_renju::notation::rule::{ForbiddenKind, RuleKind};
use rusty_renju::pattern::{PATTERN_SIZE, Pattern};
use std::simd::Simd;
use std::simd::num::SimdInt;

pub type FeatureSum = Simd<i16, EMBEDDING_SIZE>;
pub type LocalFeature = Simd<u8, EMBEDDING_SIZE>;

const PATTERN_OFFSET: usize = 6;
const PAIR_OFFSET: usize = PATTERN_OFFSET + Color::ALL.len() * 2 * PatternKey::COUNT;
const SLICE_OFFSET: usize = PAIR_OFFSET + Color::ALL.len() * 3 * PatternKey::COUNT.pow(2);
const SLICE_CLASSES: usize = 2460;
const EMBEDDING_COUNT: usize = SLICE_OFFSET + 2 * SLICE_CLASSES;
const PROJECTION_DIVISOR: i32 = 2 * WEIGHT_SCALE;

#[derive(Copy, Clone)]
pub struct SliceKey(u16);

impl SliceKey {
    pub const RADIUS: u32 = 3;
    pub const LENGTH: u32 = Self::RADIUS * 2 + 1;
    const COUNT: usize = 1 << (2 * Self::LENGTH);

    pub fn from_window(code: u64) -> Self {
        Self((code as u16) & (Self::COUNT - 1) as u16)
    }

    fn idx_usize(self) -> usize {
        self.0 as usize
    }
}

const PATTERNS: &[u8] = &[
    0, 1, 2, 4, 6, 9, 16, 18, 40, 128, 129, 130, 136, 137, 138, 168, 192, 200,
];

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct PatternKey(u8);

impl PatternKey {
    const COUNT: usize = PATTERNS.len();
    const EMPTY: Self = Self(0);

    fn idx_usize(self) -> usize {
        self.0 as usize
    }

    pub fn from_pattern(pattern: Pattern) -> DirectionContainer<Self> {
        pattern.map(|_, byte| Self(PATTERN_INDEX[byte as usize]))
    }
}

const PATTERN_INDEX: [u8; PATTERN_SIZE] = {
    let mut table = [u8::MAX; PATTERN_SIZE];

    const_for!(idx in 0, PatternKey::COUNT; {
        table[PATTERNS[idx] as usize] = idx as u8;
    });

    const_for!(unit in 0, PATTERN_SIZE; {
        if table[unit] == u8::MAX {
            table[unit] = table[shade_potential_four(unit as u8) as usize];
        }
    });

    table
};

#[derive(Copy, Clone)]
#[repr(transparent)]
struct FeatureIndex(u16);

impl FeatureIndex {
    fn stone(color: Color) -> Self {
        Self(1 + color as u16)
    }

    fn forbidden(kind: ForbiddenKind) -> Self {
        Self(2 + kind as u16)
    }

    fn pattern<const C: Color>(direction: Direction, key: PatternKey) -> Self {
        let group = C as usize * 2 + direction.kind() as usize;

        Self((PATTERN_OFFSET + group * PatternKey::COUNT + key.idx_usize()) as u16)
    }

    fn pair<const C: Color>(
        (direction, a): (Direction, PatternKey),
        (other, b): (Direction, PatternKey),
    ) -> Self {
        let (kind, a, b) = match (direction.kind(), other.kind()) {
            (DirectionKind::Straight, DirectionKind::Straight) => (0, a.min(b), a.max(b)),
            (DirectionKind::Diagonal, DirectionKind::Diagonal) => (1, a.min(b), a.max(b)),
            (DirectionKind::Straight, DirectionKind::Diagonal) => (2, a, b),
            (DirectionKind::Diagonal, DirectionKind::Straight) => (2, b, a),
        };

        let group = C as usize * 3 + kind;
        let row = group * PatternKey::COUNT + a.idx_usize();

        Self((PAIR_OFFSET + row * PatternKey::COUNT + b.idx_usize()) as u16)
    }
}

#[repr(C)]
pub struct Embedding {
    slices: [[FeatureIndex; SliceKey::COUNT]; 2],
    weights: [[i8; EMBEDDING_SIZE]; EMBEDDING_COUNT],
    pub bias: [i16; EMBEDDING_SIZE],
    shapes: [[i8; SEGMENT_SIZE]; 2 * SLICE_CLASSES],
    segment_bias: [i8; SEGMENT_SIZE],
    projection: ProjectionWeights,
}

impl Embedding {
    #[inline]
    fn lookup(&self, index: FeatureIndex) -> FeatureSum {
        Simd::from_array(self.weights[index.0 as usize]).cast()
    }

    #[inline]
    pub fn slice_delta<const D: Direction>(&self, before: SliceKey, after: SliceKey) -> (FeatureSum, SegmentFeature) {
        let indices = &self.slices[D.kind() as usize];
        let previous = indices[before.idx_usize()];
        let current = indices[after.idx_usize()];
        let delta = self.lookup(current) - self.lookup(previous);

        let row = (current.0 as usize).saturating_sub(SLICE_OFFSET);
        let shape = Simd::from_array(self.shapes[row]).cast::<i16>();
        let bias = Simd::from_array(self.segment_bias).cast::<i16>();
        (delta, shape + bias)
    }

    #[inline]
    pub fn project(&self, feature: LocalFeature) -> SegmentFeature {
        let sum = intrinsics::project(feature.as_array(), &self.projection);
        let rounded = sum + Simd::splat(PROJECTION_DIVISOR / 2);
        (rounded >> PROJECTION_DIVISOR.ilog2() as i32).cast()
    }

    pub fn tactical<const R: RuleKind>(&self, board: &Board<R>, pos: Pos) -> FeatureSum {
        if let Some(color) = board.stone_kind(pos) {
            return self.lookup(FeatureIndex::stone(color));
        }

        let mut sum = FeatureSum::splat(0);
        if let Some(kind) = board.patterns.forbidden_kind(pos) {
            sum += self.lookup(FeatureIndex::forbidden(kind));
        }

        sum += self.pattern_features::<R, { Color::Black }>(board, pos);
        sum += self.pattern_features::<R, { Color::White }>(board, pos);
        sum
    }

    #[inline]
    fn pattern_features<const R: RuleKind, const C: Color>(&self, board: &Board<R>, pos: Pos) -> FeatureSum {
        let pattern = board.patterns.field[C][pos.idx_usize()];
        if pattern.is_empty() {
            return FeatureSum::splat(0);
        }

        let indices = PatternKey::from_pattern(pattern);
        let mut sum = FeatureSum::splat(0);

        for (idx, &direction) in Direction::ALL.iter().enumerate() {
            let state = indices[direction];
            if state == PatternKey::EMPTY {
                continue;
            }

            sum += self.lookup(FeatureIndex::pattern::<C>(direction, state));

            for &other in &Direction::ALL[idx + 1 ..] {
                let second = indices[other];
                if second != PatternKey::EMPTY {
                    let pair = FeatureIndex::pair::<C>((direction, state), (other, second));
                    sum += self.lookup(pair);
                }
            }
        }

        sum
    }
}
