use rusty_renju::board::Board;
use rusty_renju::notation::color::Color;
use rusty_renju::notation::direction::Direction;
use rusty_renju::notation::pos::Pos;
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::slice::Slice;
use rusty_renju::{const_for, pattern};

pub fn find_forbidden_win<const R: RuleKind>(board: &Board<R>) -> Option<Pos> {
    let traps = board.patterns.indexes[Color::White].closed_fours & board.patterns.forbidden_field;

    traps.iter_hot_pos().find_map(|defense| {
        let direction = board.patterns.field[Color::White][defense.idx_usize()]
            .iter_closed_four_directions().next()?;
        let attack = board.closed_four_response(Color::White, defense, direction)?;
        let black_pattern = board.patterns.field[Color::Black][defense.idx_usize()];

        if board.patterns.candidate_overline_field.is_hot(defense) {
            return Some(attack);
        }

        let blocks_four = black_pattern.has_at::<{ pattern::CLOSED_FOUR_SINGLE }>(direction)
            && board.patterns.field[Color::Black][attack.idx_usize()].has_at::<{ pattern::ANY_FOUR }>(direction);
        if black_pattern.count_any_four() >= 2 + u32::from(blocks_four) {
            return Some(attack);
        }

        black_pattern.iter_three_directions()
            .filter(|&three_direction|
                three_direction != direction
                    && has_black_four_extension(board, defense, three_direction, None)
            )
            .nth(1)
            .map(|_| attack)
    })
}

pub fn winning_three_four_response<const R: RuleKind, const DEFENDING: bool>(board: &Board<R>, attack: Pos) -> Option<Pos> {
    let attacker = if DEFENDING { !board.player } else { board.player };
    let direction = board.patterns.field[attacker][attack.idx_usize()].iter_closed_four_directions().next()?;
    let defense = board.closed_four_response(attacker, attack, direction)?;
    let counter = board.patterns.field[!attacker][defense.idx_usize()];

    if !DEFENDING && !(R == RuleKind::Renju && attacker == Color::Black) {
        return (!counter.has_any_four()).then_some(defense);
    }

    if counter.has_open_four() || counter.has_any_fours() {
        return None;
    }

    let forced = if let Some(counter_direction) = counter.iter_closed_four_directions().next() {
        let response = board.closed_four_response(!attacker, defense, counter_direction)?;
        (response != attack).then_some(response)
    } else {
        None
    };

    if DEFENDING && forced.is_some() {
        return None;
    }

    if R != RuleKind::Renju || attacker != Color::Black {
        return Some(defense);
    }

    board.patterns.field[attacker][attack.idx_usize()].iter_three_directions()
        .any(|three_direction|
            three_direction != direction
                && has_black_four_extension(board, attack, three_direction, forced)
        )
        .then_some(defense)
}

fn has_black_four_extension<const R: RuleKind>(
    board: &Board<R>, origin: Pos, direction: Direction, forced: Option<Pos>,
) -> bool {
    let stones = board.slices.calculate_window::<5>(Color::Black, direction, origin).0 as usize;
    let mut extensions = BLACK_THREE_BLOCK_EXTENSION_LUT[EXTENSION][stones];

    while let Some(bit) = extensions.lowest_one() {
        let extension = origin.directional_offset_unchecked(direction, bit as isize - 4);
        extensions &= extensions - 1;

        if forced.is_some_and(|pos| pos != extension) {
            continue;
        }

        let pattern = board.patterns.field[Color::Black][extension.idx_usize()];
        if pattern.has_open_three_at(direction)
            && pattern.count_open_three() < 3
            && !pattern.has_any_four()
            && !board.patterns.candidate_overline_field.is_hot(extension)
        {
            return true;
        }
    }

    false
}

pub fn three_blocks<const R: RuleKind, const C: Color>(slice: &Slice, index: usize) -> u16 {
    if R == RuleKind::Renju && C == Color::Black {
        let (stones, _) = slice.calculate_window::<5>(C, index);
        let blocks = (((BLACK_THREE_BLOCK_EXTENSION_LUT[BLOCK][stones as usize] as u32) << index) >> 4) as u16;

        blocks & !(slice.stones[C] | slice.blocks::<C>())
    } else {
        let (stones, blocks) = slice.calculate_window::<9>(C, index);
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

static WHITE_THREE_BLOCK_LUT: [[u16; 2]; 128] = {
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
