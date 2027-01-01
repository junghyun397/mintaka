use crate::notation::color::Color;
use crate::notation::direction::Direction;
use crate::notation::pos::Pos;
use crate::notation::rule::RuleKind;
use crate::slice::{Slice, Slices};
use crate::const_for;

impl Slice {
    pub fn winner(&self) -> Option<Color> {
        if calculate_five_in_a_rows(self.stones[Color::Black]) != 0 {
            Some(Color::Black)
        } else if calculate_five_in_a_rows(self.stones[Color::White]) != 0 {
            Some(Color::White)
        } else {
            None
        }
    }

    pub fn winner_idx<const C: Color>(&self) -> Option<u32> {
        calculate_five_in_a_rows(self.stones[C]).lowest_one()
    }

    #[inline(always)]
    pub fn has_potential_pattern<const C: Color>(&self) -> bool {
        let open = !self.blocks::<C>();
        let two = open & (open >> 1);
        let five = two & (two >> 2) & (open >> 4);

        let stones = self.stones[C];
        let middle = (stones >> 1) | (stones >> 2) | (stones >> 3);
        let both_ends = stones & (stones >> 4);

        five & (middle | both_ends) != 0
    }

    pub fn three_blocks<const R: RuleKind, const C: Color>(&self, index: usize) -> u16 {
        if R == RuleKind::Renju && C == Color::Black {
            let (stones, _) = self.calculate_window::<5>(C, index);
            let blocks = (((BLACK_THREE_BLOCK_EXTENSION_LUT[BLOCK][stones as usize] as u32) << index) >> 4) as u16;

            blocks & !self.solid()
        } else {
            let (stones, blocks) = self.calculate_window::<9>(C, index);
            let occupied = (stones | blocks) as u16;
            let [left, right] = WHITE_THREE_BLOCK_LUT[((stones >> 1) & 0b1111111) as usize];

            let blocks = match (left & occupied == 0, right & occupied == 0) {
                (true, true) => left & right,
                (true, false) => left,
                (false, true) => right,
                (false, false) => 0,
            };

            (((blocks as u32) << index) >> 4) as u16
        }
    }

    #[inline]
    pub fn black_four_releases(&self, index: usize) -> u16 {
        let (stones, blocks) = self.calculate_window::<11>(Color::Black, index);
        let stones = stones | 0b100000;
        let fives = match_five_positions::<{ RuleKind::Renju }>(stones, blocks, Color::Black);

        let starts = calculate_five_in_a_rows((stones | fives) as u16);
        let ends = starts >> 1 | starts << 5;

        (((ends as u32) << index) >> 5) as u16 & !self.solid()
    }
}

impl Slices {
    #[inline]
    pub fn four_responses<const R: RuleKind>(&self, color: Color, pos: Pos, direction: Direction) -> impl Iterator<Item=Pos> {
        let (stones, blocks) = self.calculate_window::<11>(color, direction, pos);
        let mut fives = match_five_positions::<R>(stones | 0b100000, blocks, color);

        std::iter::from_fn(move || {
            let bit = fives.lowest_one()?;
            fives &= fives - 1;

            Some(pos.directional_offset_unchecked(direction, bit as isize - 5))
        }).take(2)
    }

    #[inline]
    pub fn black_three_extensions(&self, pos: Pos, direction: Direction) -> impl Iterator<Item=Pos> {
        let (stones, _) = self.calculate_window::<5>(Color::Black, direction, pos);
        let mut extensions = BLACK_THREE_BLOCK_EXTENSION_LUT[EXTENSION][stones as usize];

        std::iter::from_fn(move || {
            let bit = extensions.lowest_one()?;
            extensions &= extensions - 1;

            Some(pos.directional_offset_unchecked(direction, bit as isize - 4))
        })
    }
}

fn calculate_five_in_a_rows(stones: u16) -> u16 {
    stones
        & (stones >> 1)
        & (stones >> 2)
        & (stones >> 3)
        & (stones >> 4)
}

#[inline(always)]
fn match_five_positions<const R: RuleKind>(stones: u32, blocks: u32, color: Color) -> u32 {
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

pub const fn contains_overline(stones: u16) -> bool {
    (stones
        & (stones >> 1)
        & (stones >> 2)
        & (stones >> 3)
        & (stones >> 4)
        & (stones >> 5)) != 0
}

#[inline(always)]
pub const fn match_overline_positions(stones: u16, blocks: u16) -> u16 {
    let two = stones & (stones >> 1);
    let three = two & (stones >> 2);
    let four = two & (two >> 2);

    let matches = ((stones & (four >> 2)) << 1)         // O.OOOO
        | ((two & (three >> 3)) << 2)                   // OO.OOO
        | ((three & (two >> 4)) << 3)                   // OOO.OO
        | ((four & (stones >> 5)) << 4);                // OOOO.O

    matches & !(stones | blocks)
}

const BLOCK: usize = 0;
const EXTENSION: usize = 1;

// Board::is_valid_double_three
static BLACK_THREE_BLOCK_EXTENSION_LUT: [[u16; 32]; 2] = {
    let mut lut = [[0u16; 32]; 2];

    /* .VOO. */ lut[BLOCK][0b11000] = 0b110001100; /* VVOOOVV */
    /* .OVO. */ lut[BLOCK][0b01010] = 0b011000110; /* VVOOOVV */
    /* .OOV. */ lut[BLOCK][0b00011] = 0b001100011; /* VVOOOVV */
    /* V.OO  */ lut[BLOCK][0b10000] = 0b100101000; /* VOVOOV */
    /* VO.O  */ lut[BLOCK][0b01000] = 0b101001000; /* VOOVOV */
    /* OV.O  */ lut[BLOCK][0b10010] = 0b010100100; /* VOOVOV */
    /* O.VO  */ lut[BLOCK][0b01001] = 0b001001010; /* VOVOOV */
    /* O.OV  */ lut[BLOCK][0b00010] = 0b000100101; /* VOVOOV */
    /* OO.V  */ lut[BLOCK][0b00001] = 0b000101001; /* VOOVOV */

    const_for!(stones in 0, lut[BLOCK].len(); {
        let blocks = lut[BLOCK][stones];
        let ends = blocks.isolate_lowest_one() | blocks.isolate_highest_one();
        lut[EXTENSION][stones] = blocks & !ends;
    });

    lut
};

pub static WHITE_THREE_BLOCK_LUT: [[u16; 2]; 128] = {
    let mut lut = [[0u16; 2]; 128];

    /* OO.V... */ lut[0b0000011] = [0b000101001; 2];           /* VOOVOV */
    /* O.OV... */ lut[0b0000101] = [0b000100101; 2];           /* VOVOOV */
    /* .OOV... */ lut[0b0000110] = [0b000100011, 0b001100010]; /* VVOOOV, VOOOVV */
    /* .O.VO.. */ lut[0b0010010] = [0b001001010; 2];           /* VOVOOV */
    /* ..OVO.. */ lut[0b0010100] = [0b001000110, 0b011000100]; /* VVOOOV, VOOOVV */
    /* ..OV.O. */ lut[0b0100100] = [0b010100100; 2];           /* VOOVOV */
    /* ...VOO. */ lut[0b0110000] = [0b010001100, 0b110001000]; /* VVOOOV, VOOOVV */
    /* ...VO.O */ lut[0b1010000] = [0b101001000; 2];           /* VOOVOV */
    /* ...V.OO */ lut[0b1100000] = [0b100101000; 2];           /* VOVOOV */

    /* O.OVO.. */ lut[0b0010101] = [0b011000100; 2];           /* VOOOVV */
    /* OO.V.O. */ lut[0b0100011] = [0b000101001; 2];           /* VOOVOV */
    /* O.OV.O. */ lut[0b0100101] = [0b000100101, 0b010100100]; /* VOVOOV, VOOVOV */
    /* .OOV.O. */ lut[0b0100110] = [0b000100011; 2];           /* VVOOOV */
    /* O..VOO. */ lut[0b0110001] = [0b010001100, 0b110001000]; /* VVOOOV, VOOOVV */
    /* .O.VOO. */ lut[0b0110010] = [0b110001000; 2];           /* VOOOVV */
    /* OO.V..O */ lut[0b1000011] = [0b000101001; 2];           /* VOOVOV */
    /* O.OV..O */ lut[0b1000101] = [0b000100101; 2];           /* VOVOOV */
    /* .OOV..O */ lut[0b1000110] = [0b000100011, 0b001100010]; /* VVOOOV, VOOOVV */
    /* O..VO.O */ lut[0b1010001] = [0b101001000; 2];           /* VOOVOV */
    /* .O.VO.O */ lut[0b1010010] = [0b001001010, 0b101001000]; /* VOVOOV, VOOVOV */
    /* ..OVO.O */ lut[0b1010100] = [0b001000110; 2];           /* VVOOOV */
    /* O..V.OO */ lut[0b1100001] = [0b100101000; 2];           /* VOVOOV */
    /* .O.V.OO */ lut[0b1100010] = [0b100101000; 2];           /* VOVOOV */

    /* OO.VOO. */ lut[0b0110011] = [0b110001000; 2];           /* VOOOVV */
    /* OO.VO.O */ lut[0b1010011] = [0b101001000; 2];           /* VOOVOV */
    /* OO.V.OO */ lut[0b1100011] = [0b000101001, 0b100101000]; /* VOOVOV, VOVOOV */
    /* O.OV.OO */ lut[0b1100101] = [0b000100101; 2];           /* VOVOOV */
    /* .OOV.OO */ lut[0b1100110] = [0b000100011; 2];           /* VVOOOV */

    lut
};
