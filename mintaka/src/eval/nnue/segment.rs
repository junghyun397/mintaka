use super::model::ACTIVATION_MAX;
use rusty_renju::notation::direction::{Direction, DirectionContainer};
use rusty_renju::notation::pos::{BOARD_SIZE, U_BOARD_WIDTH as WIDTH};
use rusty_renju::slice::Slices;
use std::simd::Simd;
use std::simd::cmp::SimdOrd;
use std::simd::num::SimdInt;

pub const SEGMENT_SIZE: usize = 16;
pub const SEGMENT_LENGTH: usize = 5;

pub type SegmentFeature = Simd<i16, SEGMENT_SIZE>;
pub type SegmentSum = Simd<i32, SEGMENT_SIZE>;

#[derive(Clone)]
pub struct Segments {
    pub shapes: DirectionContainer<[SegmentFeature; BOARD_SIZE]>,
    pub messages: [SegmentFeature; BOARD_SIZE],
}

impl Segments {
    pub const EMPTY: Self = Self {
        shapes: DirectionContainer::splat([SegmentFeature::splat(0); BOARD_SIZE]),
        messages: [SegmentFeature::splat(0); BOARD_SIZE],
    };

    #[inline(always)]
    fn accumulate_slice<const D: Direction, const N: usize>(
        &self, start: usize, stride: usize, length: usize, sums: &mut [SegmentFeature; N],
    ) {
        const { assert!(N == 1 || N == BOARD_SIZE) }

        let mut sum = SegmentFeature::splat(0);
        for i in 0 .. SEGMENT_LENGTH - 1 {
            sum += self.messages[start + stride * i];
        }

        for offset in 0 .. length - (SEGMENT_LENGTH - 1) {
            let first = start + stride * offset;
            let center = first + stride * (SEGMENT_LENGTH / 2);
            let last = first + stride * (SEGMENT_LENGTH - 1);

            sum += self.messages[last];
            let feature = self.shapes[D][center] + sum;
            let active = feature.simd_clamp(Simd::splat(0), Simd::splat(ACTIVATION_MAX as i16));

            if N == 1 {
                sums[0] += active;
            } else {
                for i in 0 .. SEGMENT_LENGTH {
                    sums[first + stride * i] += active;
                }
            }

            sum -= self.messages[first];
        }
    }

    #[inline(always)]
    fn accumulate<const D: Direction, const N: usize>(&self, sums: &mut [SegmentFeature; N]) {
        match D {
            Direction::Horizontal => {
                for row in 0 .. WIDTH {
                    self.accumulate_slice::<D, N>(row * WIDTH, 1, WIDTH, sums);
                }
            }
            Direction::Vertical => {
                for col in 0 .. WIDTH {
                    self.accumulate_slice::<D, N>(col, WIDTH, WIDTH, sums);
                }
            }
            Direction::Ascending => {
                for slice in &Slices::EMPTY.ascending_slices {
                    let start = slice.start_pos.idx_usize();
                    self.accumulate_slice::<D, N>(start, WIDTH + 1, slice.length as usize, sums);
                }
            }
            Direction::Descending => {
                for slice in &Slices::EMPTY.descending_slices {
                    let start = slice.start_pos.directional_offset_unchecked(D, slice.length as isize - 1);
                    self.accumulate_slice::<D, N>(start.idx_usize(), WIDTH - 1, slice.length as usize, sums);
                }
            }
        }
    }

    #[inline(always)]
    fn sum<const D: Direction>(&self) -> SegmentSum {
        let mut sum = [SegmentFeature::splat(0); 1];
        self.accumulate::<D, 1>(&mut sum);
        sum[0].cast()
    }

    pub fn global_sum(&self) -> SegmentSum {
        self.sum::<{ Direction::Horizontal }>()
            + self.sum::<{ Direction::Vertical }>()
            + self.sum::<{ Direction::Ascending }>()
            + self.sum::<{ Direction::Descending }>()
    }

    pub fn gather(&self, sums: &mut [SegmentFeature; BOARD_SIZE]) {
        sums.fill(SegmentFeature::splat(0));

        self.accumulate::<{ Direction::Horizontal }, BOARD_SIZE>(sums);
        self.accumulate::<{ Direction::Vertical }, BOARD_SIZE>(sums);
        self.accumulate::<{ Direction::Ascending }, BOARD_SIZE>(sums);
        self.accumulate::<{ Direction::Descending }, BOARD_SIZE>(sums);
    }
}
