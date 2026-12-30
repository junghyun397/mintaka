use crate::notation::color::{Color, ColorContainer};
use crate::notation::rule::RuleKind;
use crate::slice::Slice;
use crate::slice_pattern::ExtendedMatch::{Any, NotSingleSelfStone, NotSelfStone, SelfStone};
use crate::{assert_struct_sizes, const_for, pattern};
use std::simd::Simd;
use std::simd::cmp::SimdPartialEq;

#[derive(Eq, PartialEq, Copy, Clone, Debug)]
#[repr(transparent)]
pub struct SlicePattern {
    pub patterns: u128
}

impl SlicePattern {
    pub const EMPTY: Self = Self { patterns: 0 };

    pub fn is_empty(&self) -> bool {
        self.patterns == 0
    }
    
    #[inline(always)]
    pub fn pattern_bitmap(&self) -> u16 {
        Simd::<u8, 16>::from(self.patterns.to_le_bytes())
            .simd_ne(Simd::splat(0))
            .to_bitmask() as u16
    }

    #[inline(always)]
    pub fn changed_pattern_bitmap(&self, other: Self) -> u16 {
        let old_patterns = Simd::<u8, 16>::from(self.patterns.to_le_bytes());
        let new_patterns = Simd::<u8, 16>::from(other.patterns.to_le_bytes());

        old_patterns
            .simd_ne(new_patterns)
            .to_bitmask() as u16
    }
}

const WINDOW_PADDING: usize = 3;
const WINDOW_PADDING_MASK: u64 = (1 << (2 * WINDOW_PADDING)) - 1;

impl Slice {
    #[inline(always)]
    pub fn calculate_slice_pattern<const R: RuleKind, const C: Color>(&self) -> SlicePattern {
        match R {
            RuleKind::Renju => self.scan_pattern_windows::<C, C>(),
            RuleKind::Gomoku => self.scan_pattern_windows::<C, { Color::Black }>(),
            RuleKind::Freestyle => self.scan_pattern_windows::<C, { Color::White }>(),
        }
    }

    #[inline(always)]
    fn scan_pattern_windows<const C: Color, const RC: Color>(&self) -> SlicePattern {
        let key = if C == RC { self.key } else {
            ((self.key       & 0b0101_0101_0101_0101_0101_0101_0101_0101) << 1)
                | ((self.key & 0b1010_1010_1010_1010_1010_1010_1010_1010) >> 1)
        };

        let mut windows = ((key as u64) << (2 * WINDOW_PADDING)) | WINDOW_PADDING_MASK;
        let extended_stones = (self.stones[C] as usize) << WINDOW_PADDING;

        let radius = if RC == Color::Black { 2 } else { 3 };

        let start = (self.stones[C].trailing_zeros() as usize).saturating_sub(radius);
        let end = (u16::BITS - self.stones[C].leading_zeros()) as usize;
        let end = (self.length as usize - 1).min(end + radius - 1);

        windows >>= 2 * start;

        let mut acc: SlicePattern = SlicePattern::EMPTY;
        for shift in start .. end {
            let window = windows as u16;
            windows >>= 2;

            lookup_patterns::<RC>(&mut acc, shift, window, extended_stones);
        }

        acc
    }
}

#[inline(always)]
fn lookup_patterns<const C: Color>(
    acc: &mut SlicePattern,
    shift: usize,
    window: u16,
    stones: usize,
) {
    let patch_pointer = SLICE_PATTERN_LUT.vector[window as usize][C] as usize;

    if patch_pointer != 0 {
        let slice_patch_data = unsafe {
            match C {
                Color::Black => SLICE_PATTERN_LUT.patch.black.get_unchecked(patch_pointer),
                Color::White => SLICE_PATTERN_LUT.patch.white.get_unchecked(patch_pointer),
            }
        };

        let lane_shift = (shift as isize - WINDOW_PADDING as isize) * 8;

        if slice_patch_data.patch_mask != 0 {
            acc.patterns |= shift_and_fit_u128(slice_patch_data.patch_mask, lane_shift);
        }

        if slice_patch_data.closed_four_mask != 0 {
            acc.patterns |= increase_closed_four(
                acc.patterns,
                shift_and_fit_u128(slice_patch_data.closed_four_mask, lane_shift)
            );
        }

        if slice_patch_data.extended_match != 0 {
            let left = ((stones << 2) >> shift) & 0b11; //  0  0 L1 L2 | 0 0 1 1
            let right = (stones >> (shift + 8)) & 0b11; //  0  0 R2 R1 | 0 0 1 1
            let position = left | (right << 2);         // R2 R1 L1 L2 | 1 1 1 1

            if (slice_patch_data.extended_match & (0b1 << position)) != 0 {
                acc.patterns |= shift_and_fit_u128(slice_patch_data.extended_mask, lane_shift);
            }
        }
    }
}

#[inline(always)]
fn shift_and_fit_u128(x: u64, shift: isize) -> u128 {
    // rotate_left n = rotate_left mod n 128
    // rotate_left -8 == rotate_left 120 == rotate_right 8
    (x as u128).rotate_left(shift as u32)
}

#[inline(always)]
fn increase_closed_four(mut copied: u128, mask: u128) -> u128 {
    let clear_mask = mask | (mask >> 1);
    copied >>= 1;                        // 0 0 0 | 0 1 0 | 0 1 1
    copied |= mask;                      // 1 0 0 | 1 1 0 | 1 1 1
    copied &= clear_mask;                // 1 0 0 | 1 1 0 | 1 1 0
    copied                               // 0 0 0 | 1 0 0 | 1 1 0
}

const VECTOR_MATCH_LUT_SIZE: usize = u16::MAX as usize + 1;

type VectorMatchLut = [ColorContainer<u8>; VECTOR_MATCH_LUT_SIZE];

#[derive(Copy, Clone)]
enum ExtendedMatch {
    Any,
    SelfStone,
    NotSelfStone,
    NotSingleSelfStone,
}

impl ExtendedMatch {
    const fn matches(self, first: bool, second: bool) -> bool {
        match self {
            Any => true,
            SelfStone => first,
            NotSelfStone => !first,
            NotSingleSelfStone => !first || second,
        }
    }
}

const fn extended_match(left: ExtendedMatch, right: ExtendedMatch) -> u16 {
    let mut matches = 0;
    const_for!(context in 0, 16; {
        if left.matches(context & 0b0010 != 0, context & 0b0001 != 0)
            && right.matches(context & 0b0100 != 0, context & 0b1000 != 0)
        {
            matches |= 1 << context;
        }
    });
    matches
}

#[derive(Copy, Clone, Debug)]
#[repr(align(32))]
struct SlicePatchData {
    patch_mask: u64,
    closed_four_mask: u64,
    extended_mask: u64,
    extended_match: u16,
}

assert_struct_sizes!(SlicePatchData, size=32, align=32);

impl SlicePatchData {
    const EMPTY: Self = Self {
        patch_mask: 0,
        closed_four_mask: 0,
        extended_mask: 0,
        extended_match: 0,
    };

    const fn equals(self, other: Self) -> bool {
        self.patch_mask == other.patch_mask
            && self.closed_four_mask == other.closed_four_mask
            && self.extended_mask == other.extended_mask
            && self.extended_match == other.extended_match
    }

    pub const fn merge(self, other: Self) -> Self {
        if self.extended_match != 0 && other.extended_match != 0 {
            assert!(self.extended_match == other.extended_match);
        }

        let self_fours: [u8; 8] = self.closed_four_mask.to_le_bytes();
        let other_fours: [u8; 8] = other.closed_four_mask.to_le_bytes();
        let mut double_four_mask: [u8; 8] = [0; 8];

        const_for!(idx in 0, 8; {
            if self_fours[idx] == pattern::CLOSED_FOUR_SINGLE
                && other_fours[idx] == pattern::CLOSED_FOUR_SINGLE
            {
                double_four_mask[idx] = pattern::CLOSED_FOURS;
            }
        });

        Self {
            patch_mask: self.patch_mask | other.patch_mask | u64::from_le_bytes(double_four_mask),
            closed_four_mask: self.closed_four_mask ^ other.closed_four_mask,
            extended_mask: self.extended_mask | other.extended_mask,
            extended_match: self.extended_match | other.extended_match,
        }
    }
}

const BLACK_LUT_SIZE: usize = 116;
const WHITE_LUT_SIZE: usize = 113;

#[repr(align(32))]
struct PatchLut {
    black: [SlicePatchData; BLACK_LUT_SIZE],
    white: [SlicePatchData; WHITE_LUT_SIZE],
}

#[repr(C, align(64))]
struct SlicePatternLut {
    vector: VectorMatchLut,
    patch: PatchLut,
    _dbg_black_lut_length: usize,
    _dbg_white_lut_length: usize,
}

static SLICE_PATTERN_LUT: SlicePatternLut = build_slice_pattern_lut();

#[allow(clippy::large_unopt_stack_frames)]
const fn build_slice_pattern_lut() -> SlicePatternLut {
    let mut black = PatternLutAccumulator::<{ Color::Black }, BLACK_LUT_SIZE>::EMPTY;
    let mut white = PatternLutAccumulator::<{ Color::White }, WHITE_LUT_SIZE>::EMPTY;

    macro_rules! fill_array {
        ($a:expr) => ([$a, "", "", ""]);
        ($a:expr,$b:expr) => ([$a, $b, "", ""]);
        ($a:expr,$b:expr,$c:expr) => ([$a, $b, $c, ""]);
        ($a:expr,$b:expr,$c:expr,$d:expr) => ([$a, $b, $c, $d]);
    }

    macro_rules! embed_pattern {
        (both,$mirror:ident,$pattern:literal,$($patch:literal),+) => {
            embed_pattern!(black, $mirror, $pattern, $($patch),+);
            embed_pattern!(white, $mirror, $pattern, $($patch),+);
        };
        ($color:ident,asymmetry,long-pattern,$left:ident,$pattern:literal,$right:ident,$($patch:literal),+) => {
            $color.insert($pattern, fill_array!($($patch),+), false, extended_match($left, $right));
            $color.insert($pattern, fill_array!($($patch),+), true, extended_match($right, $left));
        };
        ($color:ident,symmetry,$pattern:literal,$($patch:literal),+) => {
            $color.insert($pattern, fill_array!($($patch),+), false, 0);
        };
        ($color:ident,asymmetry,$pattern:literal,$($patch:literal),+) => {
            $color.insert($pattern, fill_array!($($patch),+), false, 0);
            $color.insert($pattern, fill_array!($($patch),+), true, 0);
        };
    }

    // potential-three

    embed_pattern!(both, asymmetry, "!..O...!", "!..OT..!");
    embed_pattern!(both, asymmetry, "!.O....!", "!.O.T..!");

    embed_pattern!(black, asymmetry, "X.O....!", "X.OT...!");
    embed_pattern!(black, asymmetry, "X..O...!", "X.TO...!");
    embed_pattern!(black, asymmetry, "X...O..!", "X.T.O..!");
    embed_pattern!(black, asymmetry, "X....O.!", "X.T..O.!");
    embed_pattern!(black, asymmetry, long-pattern, Any, "!.O....!", NotSelfStone, "!.O..T.!"); // !.O....![!]
    embed_pattern!(black, asymmetry, long-pattern, NotSelfStone, "...O..!O", SelfStone, "...OT.!O"); // [!]...O..!O[O]
    embed_pattern!(black, asymmetry, long-pattern, NotSelfStone, "....O.!O", SelfStone, "...TO.!O"); // [!]....O.!O[O]
    embed_pattern!(black, asymmetry, long-pattern, NotSelfStone, "..O...!O", NotSingleSelfStone, "..O.T.!O"); // [!]..O...!O[!|OO]
    embed_pattern!(black, asymmetry, long-pattern, NotSelfStone, ".O....!O", NotSingleSelfStone, ".O..T.!O"); // [!].O....!O[!|OO]

    embed_pattern!(white, asymmetry, "X.O....", "X.OT...");
    embed_pattern!(white, asymmetry, "X..O...", "X.TO...");
    embed_pattern!(white, asymmetry, "X...O..", "X.T.O..");
    embed_pattern!(white, asymmetry, "X....O.", "X.T..O.");
    embed_pattern!(white, asymmetry, ".O....!!", ".O..T.!!");
    embed_pattern!(white, asymmetry, ".O....OX", ".O..T.OX");
    embed_pattern!(white, asymmetry, long-pattern, Any, "!.O....O", NotSelfStone, "!.O.T..O"); // !.O....O[!]
    embed_pattern!(white, asymmetry, long-pattern, Any, ".O....!O", NotSelfStone, ".O..T.!O"); // .O....!O[!]

    // potential-closed-four

    embed_pattern!(both, asymmetry, "X.OO..X", "X.OOE.X");
    embed_pattern!(both, symmetry, "X.O.O.X", "X.OEO.X");

    // black-potential-four

    embed_pattern!(black, symmetry, "!O...O!", "!OE..O!", "!O.E.O!", "!O..EO!");
    embed_pattern!(black, asymmetry, "!.O..O!", "!EO..O!");
    embed_pattern!(black, asymmetry, "!..O.O!", "!E.O.O!");
    embed_pattern!(black, asymmetry, "!OO...!", "!OO..E!");

    embed_pattern!(black, asymmetry, "XOO...!", "XOOE..!", "XOO.E.!");
    embed_pattern!(black, asymmetry, "XO.O..!", "XOEO..!", "XO.OE.!");
    embed_pattern!(black, asymmetry, "XO..O.!", "XOE.O.!", "XO.EO.!");
    embed_pattern!(black, asymmetry, "X.OO..!", "XEOO..!");
    embed_pattern!(black, asymmetry, "X.O.O.!", "XEO.O.!");
    embed_pattern!(black, asymmetry, "X..OO.!", "XE.OO.!");

    embed_pattern!(black, asymmetry, "O.OO...!", "O.OO.E.!");
    embed_pattern!(black, asymmetry, "O.O.O..!", "O.O.OE.!");
    embed_pattern!(black, asymmetry, "O.O..O.!", "O.OE.O.!", "O.O.EO.!");
    embed_pattern!(black, asymmetry, "O..O.O.!", "O.EO.O.!");
    embed_pattern!(black, asymmetry, "O...OO.!", "O.E.OO.!");
    embed_pattern!(black, asymmetry, "O..OO..X", "O..OOE.X");
    embed_pattern!(black, asymmetry, "O..O.O.X", "O..OEO.X");
    embed_pattern!(black, asymmetry, "O...OO.X", "O..EOO.X");

    embed_pattern!(black, asymmetry, long-pattern, Any, "O..OO...", SelfStone, "O..OOE.."); // O..OO...[O]
    embed_pattern!(black, asymmetry, long-pattern, Any, "O..O.O..", SelfStone, "O..OEO.."); // O..O.O..[O]
    embed_pattern!(black, asymmetry, long-pattern, Any, "OO.OO...", NotSelfStone, "OO.OOE.."); // OO.OO...[!]
    embed_pattern!(black, asymmetry, long-pattern, Any, "OO.O.O..", NotSelfStone, "OO.OEO.."); // OO.O.O..[!]
    embed_pattern!(black, asymmetry, long-pattern, Any, "OO..OO..", NotSelfStone, "OO.EOO.."); // OO..OO..[!]

    // white-potential-four

    embed_pattern!(white, symmetry, "O...O", "OE..O", "O.E.O", "O..EO");
    embed_pattern!(white, asymmetry, ".O..O", "EO..O");
    embed_pattern!(white, asymmetry, "..O.O", "E.O.O");
    embed_pattern!(white, asymmetry, "OO...", "OO..E");

    embed_pattern!(white, asymmetry, "XOO...", "XOOE..", "XOO.E.");
    embed_pattern!(white, asymmetry, "XO.O..", "XOEO..", "XO.OE.");
    embed_pattern!(white, asymmetry, "XO..O.", "XOE.O.", "XO.EO.");
    embed_pattern!(white, asymmetry, "X.OO..", "XEOO..");
    embed_pattern!(white, asymmetry, "X.O.O.", "XEO.O.");
    embed_pattern!(white, asymmetry, "X..OO.", "XE.OO.");

    // black-open-three

    embed_pattern!(black, asymmetry, "!.OO...!", "!.OO3..!", "!.OO.3.!");
    embed_pattern!(black, asymmetry, "X..OO..!", "X.3OO..!");
    embed_pattern!(black, asymmetry, "!.O.O..!", "!.O3O..!", "!.O.O3.!");
    embed_pattern!(black, symmetry, "!.O..O.!", "!.O3.O.!", "!.O.3O.!");
    embed_pattern!(black, asymmetry, long-pattern, NotSelfStone, "..OO...O", Any, "..OO3..O"); // [!]..OO...O

    // white-open-three

    embed_pattern!(white, asymmetry, ".OO...!", ".OO.3.!");
    embed_pattern!(white, asymmetry, ".OO...O!", ".OO.3.O!");
    embed_pattern!(white, asymmetry, long-pattern, Any, ".OO...OO", NotSelfStone, ".OO.3.OO"); // .OO...OO[!]

    embed_pattern!(white, asymmetry, "!.OO...", "!.OO3..");
    embed_pattern!(white, asymmetry, "X..OO..", "X.3OO..");
    embed_pattern!(white, asymmetry, ".O.O..!", ".O.O3.!");
    embed_pattern!(white, asymmetry, ".O.O..O!", ".O.O3.O!");
    embed_pattern!(white, asymmetry, "!.O.O..", "!.O3O..");
    embed_pattern!(white, asymmetry, "!.O..O.", "!.O3.O.");
    embed_pattern!(white, asymmetry, "!O.O..O.", "!O.O3.O.");

    // black-closed-four

    embed_pattern!(black, symmetry, "!O.O.O!", "!OFO.O!", "!O.OFO!");
    embed_pattern!(black, asymmetry, "!OO.O.!", "!OO.OF!");
    embed_pattern!(black, asymmetry, "!O.OO.!", "!O.OOF!");
    embed_pattern!(black, asymmetry, "!OO..O!", "!OOF.O!", "!OO.FO!");

    embed_pattern!(black, asymmetry, "XOOO..!", "XOOOF.!", "XOOO.F!");
    embed_pattern!(black, asymmetry, "XOO.O.!", "XOOFO.!");
    embed_pattern!(black, asymmetry, "XO.OO.!", "XOFOO.!");
    embed_pattern!(black, asymmetry, "X.OOO.!", "XFOOO.!");
    embed_pattern!(black, asymmetry, "X.OOO..!", "X.OOO.C!");

    embed_pattern!(black, asymmetry, "O.OOO..!", "O.OOOF.!", "O.OOO.F!");
    embed_pattern!(black, asymmetry, "O.OO.O.!", "O.OOFO.!");
    embed_pattern!(black, asymmetry, "O.O.OO.!", "O.OFOO.!");
    embed_pattern!(black, asymmetry, "O..OOO.!", "O.FOOO.!");
    embed_pattern!(black, asymmetry, long-pattern, NotSelfStone, "..OOO..O", Any, "..OOOF.O", "C.OOO..O"); // [!]..OOO..O

    // white-closed-four

    embed_pattern!(white, symmetry, "!O.O.O!", "!OFO.O!", "!O.OFO!");
    embed_pattern!(white, asymmetry, "OOO..!", "OOO.F!");

    embed_pattern!(white, symmetry, "OO..OO", "OOF.OO", "OO.FOO");
    embed_pattern!(white, asymmetry, "OO..O!", "OOF.O!", "OO.FO!");
    embed_pattern!(white, asymmetry, "OO.O.O!", "OO.OFO!");

    embed_pattern!(white, asymmetry, "OO.O.!", "OO.OF!");
    embed_pattern!(white, asymmetry, "O.OO.!", "O.OOF!");

    embed_pattern!(white, asymmetry, "XOOO..!", "XOOOF.!");
    embed_pattern!(white, asymmetry, "XOO.O.", "XOOFO.");
    embed_pattern!(white, asymmetry, "XO.OO.", "XOFOO.");
    embed_pattern!(white, asymmetry, "X.OOO.", "XFOOO.");
    embed_pattern!(white, asymmetry, "X.OOO..", "X.OOO.C");
    embed_pattern!(white, asymmetry, "O.OOO..", "O.OOO.C");

    // black open-four

    embed_pattern!(black, asymmetry, "!.OOO..!", "!.OOO4.!", "!.OOO.F!", "!COOO..!", "!.OOOC.!");
    embed_pattern!(black, asymmetry, "!.OO.O.!", "!.OO4O.!", "!COO.O.!", "!.OOCO.!", "!.OO.OC!");

    // white-open-four

    embed_pattern!(white, asymmetry, ".OOO..", ".OOO4.", "COOO..", ".OOOC.");
    embed_pattern!(white, asymmetry, ".OO.O.", ".OO4O.", "COO.O.", ".OOCO.", ".OO.OC");

    // black-five

    embed_pattern!(black, symmetry, "!OO.OO!", "!OO5OO!");
    embed_pattern!(black, asymmetry, "!OOO.O!", "!OOO5O!");
    embed_pattern!(black, asymmetry, "!OOOO.!", "!OOOO5!");

    // white-five

    embed_pattern!(white, symmetry, "OO.OO", "OO5OO");
    embed_pattern!(white, asymmetry, "OOO.O", "OOO5O");
    embed_pattern!(white, asymmetry, "OOOO.", "OOOO5");

    let mut vector = [ColorContainer::splat(0); VECTOR_MATCH_LUT_SIZE];
    black.compress_into(&mut vector);
    white.compress_into(&mut vector);

    SlicePatternLut {
        vector,
        patch: PatchLut { black: black.patches, white: white.patches },
        _dbg_black_lut_length: black.patch_count,
        _dbg_white_lut_length: white.patch_count,
    }
}

struct PatternLutAccumulator<const C: Color, const N: usize> {
    buckets: [[u8; 4]; VECTOR_MATCH_LUT_SIZE],
    patches: [SlicePatchData; N],
    patch_count: usize,
}

impl<const C: Color, const N: usize> PatternLutAccumulator<C, N> {
    const EMPTY: Self = Self {
        buckets: [[0; 4]; VECTOR_MATCH_LUT_SIZE],
        patches: [SlicePatchData::EMPTY; N],
        patch_count: 1,
    };

    const fn insert(&mut self, pattern: &str, patches: [&str; 4], reversed: bool, extended_match: u16) {
        let patch = build_slice_patch_data(extended_match, reversed, patches);
        let index = self.find_or_insert_patch(patch);
        let variants = parse_vector_variant_literal(pattern, reversed);

        self.insert_variants(&variants, 0, 0, index);
    }

    const fn insert_variants(&mut self, variants: &VectorVariants, depth: usize, key: usize, index: u8) {
        if depth == variants.len() {
            let bucket = &mut self.buckets[key];
            const_for!(idx in 0, bucket.len(); {
                if bucket[idx] == 0 {
                    bucket[idx] = index;
                    return;
                }
            });

            unreachable!()
        }

        let shift = depth * 2;
        let variant = variants[depth];

        if variant.stone {
            let stone = (C as usize + 1) << shift;
            self.insert_variants(variants, depth + 1, key | stone, index);
        }

        if variant.block {
            let opponent = (C.reversed() as usize + 1) << shift;
            let boundary = 0b11 << shift;

            self.insert_variants(variants, depth + 1, key | opponent, index);
            self.insert_variants(variants, depth + 1, key | boundary, index);
        }

        if variant.empty {
            self.insert_variants(variants, depth + 1, key, index);
        }
    }

    const fn find_or_insert_patch(&mut self, patch: SlicePatchData) -> u8 {
        const_for!(idx in 0, self.patch_count; {
            if self.patches[idx].equals(patch) {
                return idx as u8;
            }
        });

        let index = self.patch_count;
        self.patches[index] = patch;
        self.patch_count += 1;

        index as u8
    }

    const fn compress_into(&mut self, vector: &mut VectorMatchLut) {
        const_for!(key in 0, self.buckets.len(); {
            let bucket = self.buckets[key];
            vector[key].0[C as usize] = if bucket[1] == 0 {
                bucket[0]
            } else {
                let mut merged = SlicePatchData::EMPTY;

                const_for!(idx in 0, bucket.len(); {
                    merged = merged.merge(self.patches[bucket[idx] as usize]);
                });

                self.find_or_insert_patch(merged)
            };
        });
    }
}

const fn build_slice_patch_data(extended_match: u16, reversed: bool, sources: [&str; 4]) -> SlicePatchData {
    let mut patch_mask: [u8; 8] = [0; 8];
    let mut closed_four_mask: [u8; 8] = [0; 8];

    const_for!(idx in 0, 4; {
        if !sources[idx].is_empty() {
            let (pos, kind) = parse_patch_literal(sources[idx], reversed);

            if kind == pattern::CLOSED_FOUR_SINGLE {
                closed_four_mask[pos] = pattern::CLOSED_FOUR_SINGLE;
            } else {
                patch_mask[pos] |= kind;
            }
        }
    });

    if extended_match != 0 {
        SlicePatchData {
            patch_mask: 0,
            closed_four_mask: 0,
            extended_mask: u64::from_le_bytes(patch_mask) | u64::from_le_bytes(closed_four_mask),
            extended_match,
        }
    } else {
        SlicePatchData {
            patch_mask: u64::from_le_bytes(patch_mask),
            closed_four_mask: u64::from_le_bytes(closed_four_mask),
            extended_mask: 0,
            extended_match,
        }
    }
}

#[derive(Copy, Clone, Default)]
struct VectorVariantElement {
    stone: bool,
    block: bool,
    empty: bool,
}

type VectorVariants = [VectorVariantElement; 8];

const fn parse_vector_variant_literal(source: &str, reversed: bool) -> VectorVariants {
    let mut acc: VectorVariants = [VectorVariantElement { stone: true, block: true, empty: true }; 8];

    const_for!(idx in 0, source.len(); {
        let pos = if reversed { 7 - idx } else { idx };
        acc[pos] = match source.as_bytes()[idx] as char {
            'O' => VectorVariantElement { stone: true, block: false, empty: false },
            'X' => VectorVariantElement { stone: false, block: true, empty: false },
            '!' => VectorVariantElement { stone: false, block: true, empty: true },
            '.' => VectorVariantElement { stone: false, block: false, empty: true },
            _ => unreachable!(),
        };
    });

    acc
}

const fn parse_patch_literal(source: &str, reversed: bool) -> (usize, u8) {
    const_for!(idx in 0, source.len(); {
        let pos = if reversed { 7 - idx } else { idx };
        match source.as_bytes()[idx] as char {
            'T' => return (pos, pattern::POTENTIAL_THREE),
            'E' => return (pos, pattern::POTENTIAL_FOUR),
            '3' => return (pos, pattern::OPEN_THREE),
            'C' => return (pos, pattern::CLOSE_THREE),
            '4' => return (pos, pattern::OPEN_FOUR),
            'F' => return (pos, pattern::CLOSED_FOUR_SINGLE),
            '5' => return (pos, pattern::FIVE),
            _ => {}
        }
    });

    unreachable!()
}

#[cfg(test)]
mod dbg_lut_length {
    use super::*;

    #[test]
    fn test_dbg_lut_length() {
        let slice_pattern_lut = build_slice_pattern_lut();

        assert_eq!(slice_pattern_lut._dbg_black_lut_length, BLACK_LUT_SIZE);
        assert_eq!(slice_pattern_lut._dbg_white_lut_length, WHITE_LUT_SIZE);
    }
}
