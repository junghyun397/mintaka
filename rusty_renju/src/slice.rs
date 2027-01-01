use crate::notation::color::{Color, ColorContainer};
use crate::notation::direction::Direction;
use crate::notation::pos;
use crate::notation::pos::Pos;
use crate::utils::empty::Empty;
use crate::{assert_struct_sizes, const_for, const_max};

pub const DIAGONAL_SLICE_AMOUNT: usize = pos::U_BOARD_WIDTH * 2 - 4 - 4 - 1;
const I_DIAGONAL_SLICE_AMOUNT: isize = DIAGONAL_SLICE_AMOUNT as isize;
pub const TOTAL_SLICE_AMOUNT: usize = pos::U_BOARD_WIDTH * 2 + DIAGONAL_SLICE_AMOUNT * 2;
const DIAGONAL_BOARD_PADDING: isize = 5 - pos::I_BOARD_WIDTH;

#[derive(Debug, Copy, Clone)]
#[repr(C, align(16))]
pub struct Slice {
    pub idx: u8,
    pub length: u8,
    pub start_col: u8,
    pub start_pos: Pos,
    pub stones: ColorContainer<u16>,
    pub pattern_bitmap: ColorContainer<u16>,
    pub key: u32,
}

assert_struct_sizes!(Slice, size=16, align=16);

impl Slice {
    const PLACEHOLDER: Self = unsafe { std::mem::zeroed() };

    pub const fn empty(idx: u8, length: u8, start_row: u8, start_col: u8) -> Self {
        Slice {
            idx,
            length,
            start_col,
            start_pos: Pos::from_cartesian(start_row, start_col),
            stones: ColorContainer::new(0, 0),
            pattern_bitmap: ColorContainer::new(0, 0),
            key: u32::MAX << (2 * length),
        }
    }

    #[inline(always)]
    pub fn set(mut self, color: Color, idx: u8) -> Self {
        self.set_mut(color, idx);
        self
    }

    #[inline(always)]
    pub fn unset(mut self, color: Color, idx: u8) -> Self {
        self.unset_mut(color, idx);
        self
    }

    #[inline(always)]
    pub fn set_mut(&mut self, color: Color, idx: u8) {
        self.stones[color] |= 0b1 << idx;
        self.key |= (color as u32 + 1) << (2 * idx);
    }

    #[inline(always)]
    pub fn unset_mut(&mut self, color: Color, idx: u8) {
        self.stones[color] &= !(0b1 << idx);
        self.key &= !(0b11 << (2 * idx));
    }

    #[inline(always)]
    pub fn is_empty(&self, idx: u8) -> bool {
        let mask = 0b1 << idx;
        (self.stones[Color::Black] | self.stones[Color::White]) & mask == 0
    }

    #[inline(always)]
    pub fn stone_kind(&self, idx: u8) -> Option<Color> {
        let mask = 0b1 << idx;

        if self.stones[Color::Black] & mask == mask {
            Some(Color::Black)
        } else if self.stones[Color::White] & mask == mask {
            Some(Color::White)
        } else {
            None
        }
    }

    #[inline(always)]
    pub const fn slices_idx<const D: Direction>(slice_idx: u8) -> usize {
        let offset = match D {
            Direction::Horizontal => 0,
            Direction::Vertical => pos::U_BOARD_WIDTH,
            Direction::Ascending => pos::U_BOARD_WIDTH * 2,
            Direction::Descending => pos::U_BOARD_WIDTH * 2 + DIAGONAL_SLICE_AMOUNT,
        };

        offset + slice_idx as usize
    }

    #[inline(always)]
    pub fn calculate_slice_idx(&self, direction: Direction, pos: Pos) -> usize {
        match direction {
            Direction::Vertical => pos.row_usize(),
            Direction::Horizontal => pos.col_usize(),
            _ => pos.col_usize() - self.start_col as usize
        }
    }

    #[inline(always)]
    pub fn calculate_window<const WINDOW_SIZE: usize>(&self, color: Color, index: usize) -> (u32, u32) {
        let padding = (WINDOW_SIZE - 1) / 2;
        let mask = u32::MAX >> (32 - WINDOW_SIZE);

        let stones = ((self.stones[color] as u32) << padding) >> index;
        let blocks = u16::MAX << self.length | self.stones[!color];
        let blocks = (((blocks as u32) << padding) | ((1 << padding) - 1)) >> index;

        (stones & mask, blocks & mask)
    }

    #[inline(always)]
    pub fn blocks<const C: Color>(&self) -> u16 {
        u16::MAX << self.length | self.stones[!C]
    }

    #[inline(always)]
    pub fn solid(&self) -> u16 {
        u16::MAX << self.length | self.stones[Color::Black] | self.stones[Color::White]
    }
}

#[derive(Debug, Copy, Clone)]
pub struct Slices {
    pub horizontal_slices: [Slice; pos::U_BOARD_WIDTH],
    pub vertical_slices: [Slice; pos::U_BOARD_WIDTH],
    pub ascending_slices: [Slice; DIAGONAL_SLICE_AMOUNT],
    pub descending_slices: [Slice; DIAGONAL_SLICE_AMOUNT],
}

impl Empty for Slices {
    fn empty() -> Self {
        Slices::EMPTY
    }
}

impl Slices {
    pub const EMPTY: Self = {
        let mut horizontal_slices = [Slice::PLACEHOLDER; pos::U_BOARD_WIDTH];
        let mut vertical_slices = [Slice::PLACEHOLDER; pos::U_BOARD_WIDTH];
        let mut ascending_slices = [Slice::PLACEHOLDER; DIAGONAL_SLICE_AMOUNT];
        let mut descending_slices = [Slice::PLACEHOLDER; DIAGONAL_SLICE_AMOUNT];

        const_for!(idx in 0, pos::U_BOARD_WIDTH; {
            horizontal_slices[idx] = Slice::empty(idx as u8, pos::BOARD_WIDTH, idx as u8, 0);
            vertical_slices[idx] = Slice::empty(idx as u8, pos::BOARD_WIDTH, 0, idx as u8);
        });

        const_for!(idx in 0, DIAGONAL_SLICE_AMOUNT; {
            let seq_num = idx as isize + DIAGONAL_BOARD_PADDING;
            let len = (seq_num.abs() - pos::I_BOARD_WIDTH).unsigned_abs() as u8;
            let start_offset = const_max!(0, -seq_num) as u8;
            let end_offset = const_max!(0, seq_num) as u8;

            ascending_slices[idx] = Slice::empty(
                idx as u8,
                len,
                start_offset,
                end_offset,
            );
            descending_slices[idx] = Slice::empty(
                idx as u8,
                len,
                pos::BOARD_WIDTH - 1 - start_offset,
                end_offset
            );
        });

        Self {
            horizontal_slices,
            vertical_slices,
            ascending_slices,
            descending_slices,
        }
    };

    #[inline(always)]
    pub fn set(&mut self, color: Color, pos: Pos) {
        self.for_each_slice_mut(pos, |slice, idx| slice.set_mut(color, idx));
    }

    #[inline(always)]
    pub fn unset(&mut self, color: Color, pos: Pos) {
        self.for_each_slice_mut(pos, |slice, idx| slice.unset_mut(color, idx));
    }

    #[inline(always)]
    fn for_each_slice_mut(&mut self, pos: Pos, apply: impl Fn(&mut Slice, u8)) {
        apply(&mut self.horizontal_slices[pos.row_usize()], pos.col());
        apply(&mut self.vertical_slices[pos.col_usize()], pos.row());

        if let Some(slice) = self.ascending_slice_mut(pos) {
            let idx = pos.col() - slice.start_col;
            apply(slice, idx);
        }

        if let Some(slice) = self.descending_slice_mut(pos) {
            let idx = pos.col() - slice.start_col;
            apply(slice, idx);
        }
    }

    pub fn access_slice_unchecked(&self, direction: Direction, pos: Pos) -> &Slice {
        match direction {
            Direction::Horizontal => &self.horizontal_slices[pos.row_usize()],
            Direction::Vertical => &self.vertical_slices[pos.col_usize()],
            Direction::Ascending => &self.ascending_slices[Self::calculate_ascending_slice_idx(pos) as usize],
            Direction::Descending => &self.descending_slices[Self::calculate_descending_slice_idx(pos) as usize],
        }
    }

    #[inline(always)]
    pub fn calculate_window<const WINDOW_SIZE: usize>(&self, color: Color, direction: Direction, pos: Pos) -> (u32, u32) {
        let slice = self.access_slice_unchecked(direction, pos);
        let slice_idx = slice.calculate_slice_idx(direction, pos);

        slice.calculate_window::<WINDOW_SIZE>(color, slice_idx)
    }

    pub fn simulate_set_slices(&self, color: Color, pos: Pos) -> [(Direction, u16); 4] {
        [
            (Direction::Horizontal, self.horizontal_slices[pos.row_usize()].stones[color] | (0b1 << pos.col_usize())),
            (Direction::Vertical, self.vertical_slices[pos.col_usize()].stones[color] | (0b1 << pos.row_usize())),
            (Direction::Ascending, Self::ascending_slice_idx(pos).map(|idx|
                self.ascending_slices[idx].stones[color] | (0b1 << (pos.col() - self.ascending_slices[idx].start_col))
            ).unwrap_or(0)),
            (Direction::Descending, Self::descending_slice_idx(pos).map(|idx|
                self.descending_slices[idx].stones[color] | (0b1 << (pos.col() - self.descending_slices[idx].start_col))
            ).unwrap_or(0)),
        ]
    }

    pub fn slice_start_pos(direction: Direction, pos: Pos) -> Pos {
        const ASCENDING_POS_STEP: u8 = pos::BOARD_WIDTH + 1;
        const DESCENDING_POS_STEP: u8 = pos::BOARD_WIDTH - 1;

        match direction {
            Direction::Horizontal => Pos::from_index(pos.idx() - pos.col()),
            Direction::Vertical => Pos::from_index(pos.col()),
            Direction::Ascending => Pos::from_index(
                pos.idx() - ASCENDING_POS_STEP * pos.row().min(pos.col())
            ),
            Direction::Descending => Pos::from_index(
                pos.idx() + DESCENDING_POS_STEP * pos.col().min(pos::BOARD_WIDTH - 1 - pos.row())
            )
        }
    }

    #[inline]
    fn calculate_ascending_slice_idx(pos: Pos) -> isize {
        // y = x + b, b = y - x (reversed row sequence)
        I_DIAGONAL_SLICE_AMOUNT - (pos.row() as isize - pos.col() as isize + pos::I_BOARD_WIDTH - 4)
    }

    #[inline]
    fn ascending_slice_idx(pos: Pos) -> Option<usize> {
        let idx = Self::calculate_ascending_slice_idx(pos);
        (0 .. I_DIAGONAL_SLICE_AMOUNT).contains(&idx)
            .then_some(idx as usize)
    }

    #[inline]
    pub fn ascending_slice(&self, pos: Pos) -> Option<&Slice> {
        Self::ascending_slice_idx(pos).map(|idx| &self.ascending_slices[idx])
    }

    #[inline]
    pub fn ascending_slice_mut(&mut self, pos: Pos) -> Option<&mut Slice> {
        Self::ascending_slice_idx(pos).map(|idx| &mut self.ascending_slices[idx])
    }

    #[inline]
    fn calculate_descending_slice_idx(pos: Pos) -> isize {
        // y = -x + 15 + b, b = y + x - 15
        pos.row() as isize + pos.col() as isize - 4
    }

    #[inline]
    fn descending_slice_idx(pos: Pos) -> Option<usize> {
        let idx = Self::calculate_descending_slice_idx(pos);
        (0 .. I_DIAGONAL_SLICE_AMOUNT).contains(&idx)
            .then_some(idx as usize)
    }

    #[inline]
    pub fn descending_slice(&self, pos: Pos) -> Option<&Slice> {
        Self::descending_slice_idx(pos).map(|idx| &self.descending_slices[idx])
    }

    #[inline]
    pub fn descending_slice_mut(&mut self, pos: Pos) -> Option<&mut Slice> {
        Self::descending_slice_idx(pos).map(|idx| &mut self.descending_slices[idx])
    }
}
