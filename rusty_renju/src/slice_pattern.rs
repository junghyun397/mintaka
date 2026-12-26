use crate::notation::color::Color;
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

impl Slice {
    #[inline(always)]
    pub fn calculate_slice_pattern<const R: RuleKind, const C: Color>(&self) -> SlicePattern {
        // padding = 3
        let extended_stones: usize = (self.stones[C] as usize) << 3;
        let extended_blocks: usize = (self.blocks::<C>() as usize) << 3 | 0b111;

        let mut acc: SlicePattern = SlicePattern::EMPTY;
        for shift in 0 .. self.length as usize - 1 {
            let stones = (extended_stones >> shift) & 0x00FF;
            let blocks = (extended_blocks >> shift) & 0x00FF;

            lookup_patterns::<R, C>(
                &mut acc,
                shift,
                encode_vector_match_key(stones, blocks),
                extended_stones,
            );
        }

        acc
    }
}

#[inline(always)]
fn lookup_patterns<const R: RuleKind, const C: Color>(
    acc: &mut SlicePattern,
    shift: usize,
    key: usize,
    stones: usize,
) {
    let patch_pointer = match (R, C) {
        (RuleKind::Renju, Color::Black) | (RuleKind::Gomoku, _) => SLICE_PATTERN_LUT.vector.black[key],
        (RuleKind::Renju, Color::White) | (RuleKind::Freestyle, _) => SLICE_PATTERN_LUT.vector.white[key],
    };

    if patch_pointer != 0 {
        let slice_patch_data = unsafe { match (R, C) {
            (RuleKind::Renju, Color::Black) | (RuleKind::Gomoku, _) =>
                SLICE_PATTERN_LUT.patch.black.get_unchecked(patch_pointer as usize),
            (RuleKind::Renju, Color::White) | (RuleKind::Freestyle, _) =>
                SLICE_PATTERN_LUT.patch.white.get_unchecked(patch_pointer as usize),
        } };

        let lane_shift = (shift as isize - 3) * 8;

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
    if shift < 0 {
        (x as u128) >> -shift
    } else {
        (x as u128) << shift
    }
}

#[inline(always)]
fn increase_closed_four(mut copied: u128, mask: u128) -> u128 {
    let clear_mask = mask | (mask >> 1);
    copied >>= 1;                        // 0 0 0 | 0 1 0 | 0 1 1
    copied |= mask;                      // 1 0 0 | 1 1 0 | 1 1 1
    copied &= clear_mask;                // 1 0 0 | 1 1 0 | 1 1 0
    copied                               // 0 0 0 | 1 0 0 | 1 1 0
}

pub fn five_in_a_row_idx(stones: u16) -> Option<u32> {
    calculate_five_in_a_rows(stones).lowest_one()
}

fn calculate_five_in_a_rows(stones: u16) -> u16 {
    stones
        & (stones >> 1)
        & (stones >> 2)
        & (stones >> 3)
        & (stones >> 4)
}

pub fn contains_five_in_a_row(stones: u16) -> bool {
    calculate_five_in_a_rows(stones) != 0
}

#[inline(always)]
pub(crate) fn match_five_positions<const R: RuleKind>(stones: u32, blocks: u32, color: Color) -> u32 {
    let window_mask = match (R, color) {
        (RuleKind::Renju, Color::Black) | (RuleKind::Gomoku, _) => !(stones | (stones >> 6)) & 0b11111,
        (RuleKind::Renju, Color::White) | (RuleKind::Freestyle, _) => 0b11111,
    };

    let shifted = stones >> 1;
    let two = shifted & (shifted >> 1);
    let three = two & (shifted >> 2);
    let four = two & (two >> 2);

    let matches = (((four >> 1) & window_mask) << 1)    // .OOOO
        | ((shifted & (three >> 2) & window_mask) << 2) // O.OOO
        | ((two & (two >> 3) & window_mask) << 3)       // OO.OO
        | ((three & (shifted >> 4) & window_mask) << 4) // OOO.O
        | ((four & window_mask) << 5);                  // OOOO.

    matches & !(stones | blocks)
}

#[inline(always)]
pub fn match_overline_positions(stones: u16, blocks: u16) -> u16 {
    let two = stones & (stones >> 1);
    let three = two & (stones >> 2);
    let four = two & (two >> 2);

    let matches = ((stones & (four >> 2)) << 1)         // O.OOOO
        | ((two & (three >> 3)) << 2)                   // OO.OOO
        | ((three & (two >> 4)) << 3)                   // OOO.OO
        | ((four & (stones >> 5)) << 4);                // OOOO.O

    matches & !(stones | blocks)
}

pub fn contains_overline(stones: u16) -> bool {
    (stones
        & (stones >> 1)
        & (stones >> 2)
        & (stones >> 3)
        & (stones >> 4)
        & (stones >> 5)) != 0
}

const VECTOR_MATCH_LUT_SIZE: usize = u16::MAX as usize + 1;

// attempted 3^8 + 1 lookup table using base-3 and nibble-based indexing,
// but observed over 60% slowdown due to pipeline stalls.
// to avoid pipeline stalls, use simpler indexing.
#[inline]
const fn encode_vector_match_key(stones: usize, blocks: usize) -> usize {
    (blocks << 8) | stones
}

// 128 KiB
#[repr(align(32))]
struct VectorMatchLut {
    black: [u8; VECTOR_MATCH_LUT_SIZE],
    white: [u8; VECTOR_MATCH_LUT_SIZE],
}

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

struct SlicePatternLut {
    vector: VectorMatchLut,
    patch: PatchLut,
    _dbg_black_lut_length: usize,
    _dbg_white_lut_length: usize,
}

static SLICE_PATTERN_LUT: SlicePatternLut = build_slice_pattern_lut();

#[allow(unused_mut)]
const fn build_slice_pattern_lut() -> SlicePatternLut {
    let mut slice_pattern_lut = {
        let initial_patch_data = SlicePatchData::EMPTY;

        SlicePatternLut {
            vector: VectorMatchLut {
                black: [0; VECTOR_MATCH_LUT_SIZE],
                white: [0; VECTOR_MATCH_LUT_SIZE],
            },
            patch: PatchLut {
                black: [initial_patch_data; BLACK_LUT_SIZE],
                white: [initial_patch_data; WHITE_LUT_SIZE],
            },
            _dbg_black_lut_length: 0,
            _dbg_white_lut_length: 0,
        }
    };

    let mut temp_vector_match_lut_black: [[u8; 4]; VECTOR_MATCH_LUT_SIZE] = [[0; 4]; VECTOR_MATCH_LUT_SIZE];
    let mut temp_vector_match_lut_white: [[u8; 4]; VECTOR_MATCH_LUT_SIZE] = [[0; 4]; VECTOR_MATCH_LUT_SIZE];

    let mut patch_top_black: usize = 0;
    let mut patch_top_white: usize = 0;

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
            flash_pattern!($color, rev=false, extended_match($left, $right), $pattern, fill_array!($($patch),+));
            flash_pattern!($color, rev=true, extended_match($right, $left), $pattern, fill_array!($($patch),+));
        };
        ($color:ident,symmetry,$pattern:literal,$($patch:literal),+) => {
            flash_pattern!($color, rev=false, 0, $pattern, fill_array!($($patch),+));
        };
        ($color:ident,asymmetry,$pattern:literal,$($patch:literal),+) => {
            flash_pattern!($color, rev=false, 0, $pattern, fill_array!($($patch),+));
            flash_pattern!($color, rev=true, 0, $pattern, fill_array!($($patch),+));
        };
    }

    macro_rules! flash_pattern {
        (black,rev=$rev:expr,$extended_match:expr,$pattern:literal,$patches:expr) => {
            flash_pattern!(rev=$rev, temp_vector_match_lut_black, slice_pattern_lut.patch.black, patch_top_black, $extended_match, $pattern, $patches);
        };
        (white,rev=$rev:expr,$extended_match:expr,$pattern:literal,$patches:expr) => {
            flash_pattern!(rev=$rev, temp_vector_match_lut_white, slice_pattern_lut.patch.white, patch_top_white, $extended_match, $pattern, $patches);
        };
        (rev=$rev:expr,$vector_expr:expr,$patch_expr:expr,$patch_top_expr:expr,$extended_match:expr,$pattern:literal,$patches:expr) => {{
            let patch_pointer = find_or_insert_patch(
                &mut $patch_expr,
                &mut $patch_top_expr,
                build_slice_patch_data($extended_match, $rev, $patches)
            );

            let vector_variants = parse_vector_variant_literal($pattern, $rev);
            flash_vector_variants(&mut $vector_expr, patch_pointer, vector_variants, 0, 0, 0);
        }};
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

    slice_pattern_lut._dbg_black_lut_length = compress_pattern_lut(
        temp_vector_match_lut_black,
        &mut slice_pattern_lut.vector.black,
        &mut slice_pattern_lut.patch.black,
        patch_top_black
    );

    slice_pattern_lut._dbg_white_lut_length = compress_pattern_lut(
        temp_vector_match_lut_white,
        &mut slice_pattern_lut.vector.white,
        &mut slice_pattern_lut.patch.white,
        patch_top_white
    );

    slice_pattern_lut
}

const fn flash_vector_variant(
    lut: &mut [[u8; 4]; VECTOR_MATCH_LUT_SIZE],
    patch_pointer: usize,
    variants: VectorVariants,
    depth: usize,
    stones: u16,
    blocks: u16
) {
    if depth < 7 {
        flash_vector_variants(lut, patch_pointer, variants, depth + 1, stones, blocks)
    } else {
        let lut_key = encode_vector_match_key(stones as usize, blocks as usize);

        let mut bucket = lut[lut_key];

        const_for!(idx in 0, 4; {
            if bucket[idx] == 0 {
                bucket[idx] = patch_pointer as u8;
                lut[lut_key] = bucket;
                return;
            }
        });

        unreachable!()
    }
}

const fn flash_vector_variants(
    lut: &mut [[u8; 4]; VECTOR_MATCH_LUT_SIZE],
    patch_pointer: usize,
    variants: VectorVariants,
    depth: usize,
    stones: u16,
    blocks: u16
) {
    if variants[depth].stone {
        let new_stones = (0b1 << depth) | stones;
        flash_vector_variant(lut, patch_pointer, variants, depth, new_stones, blocks);
    }

    if variants[depth].block {
        let new_blocks = (0b1 << depth) | blocks;
        flash_vector_variant(lut, patch_pointer, variants, depth, stones, new_blocks);
    }

    if variants[depth].empty {
        flash_vector_variant(lut, patch_pointer, variants, depth, stones, blocks);
    }
}

const fn find_or_insert_patch<const N: usize>(
    patches: &mut [SlicePatchData; N],
    patch_top: &mut usize,
    candidate: SlicePatchData
) -> usize {
    const_for!(idx in 0, *patch_top + 1; {
        if patches[idx].equals(candidate) {
            return idx;
        }
    });

    *patch_top += 1;
    patches[*patch_top] = candidate;
    *patch_top
}

const fn compress_pattern_lut<const N: usize>(
    temp_vector: [[u8; 4]; VECTOR_MATCH_LUT_SIZE],
    vector: &mut [u8; VECTOR_MATCH_LUT_SIZE],
    patch: &mut [SlicePatchData; N],
    mut patch_top: usize
) -> usize {
    const_for!(idx in 0, temp_vector.len(); {
        let patch_pointer_bucket = temp_vector[idx];
        vector[idx] = if patch_pointer_bucket[1] != 0 {
            let mut merged = SlicePatchData::EMPTY;

            const_for!(i in 0, 4; {
                merged = merged.merge(patch[patch_pointer_bucket[i] as usize]);
            });

            find_or_insert_patch(patch, &mut patch_top, merged) as u8
        } else {
            patch_pointer_bucket[0]
        };
    });

    patch_top + 1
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
