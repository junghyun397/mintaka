use crate::bitfield::Bitfield;
use crate::hash_key::HashKey;
use crate::notation::color::{Color, ColorContainer};
use crate::notation::direction::{Direction, DirectionContainer};
use crate::notation::pos::{MaybePos, Pos};
use crate::notation::rule::RuleKind;
use crate::pattern::{CLOSED_FOUR_SINGLE, Patterns};
use crate::pattern_index::PatternIndex;
use crate::slice::{Slice, Slices};
use crate::slice_pattern;
use crate::utils::empty::Empty;
use std::hash::{Hash, Hasher};
#[cfg(feature = "typeshare")]
use typeshare::typeshare;

#[cfg_attr(feature = "typeshare", typeshare(serialized_as = "BoardData"))]
#[cfg_attr(feature = "serde", derive(serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "crate::board_io::BoardData"))]
#[derive(Debug, Copy, Clone)]
pub struct Board<const R: RuleKind> {
    pub player_color: Color,
    pub stones: u8,
    pub slices: Slices,
    pub patterns: Patterns<R>,
    pub hot_field: Bitfield,
    pub stone_fields: ColorContainer<Bitfield>,
    pub hash_key: HashKey,
}

impl<const R: RuleKind> PartialEq for Board<R> {
    fn eq(&self, other: &Self) -> bool {
        self.hash_key == other.hash_key && self.stone_fields == other.stone_fields
    }
}

impl<const R: RuleKind> Hash for Board<R> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash_key.hash(state);
    }
}

impl<const R: RuleKind> Empty for Board<R> {
    fn empty() -> Self {
        Self {
            player_color: Color::Black,
            stones: 0,
            slices: Slices::EMPTY,
            patterns: Patterns::empty(),
            hot_field: Bitfield::empty(),
            stone_fields: ColorContainer::empty(),
            hash_key: HashKey::empty(),
        }
    }
}

#[derive(std::marker::ConstParamTy, Eq, PartialEq)]
pub enum MoveType {
    Set, Unset
}

#[derive(Debug, Copy, Clone)]
pub struct MoveArtifact {
    pub directions: ColorContainer<DirectionContainer<u16>>,
    pub positions: Bitfield,
}

impl Empty for MoveArtifact {
    fn empty() -> Self {
        Self::EMPTY
    }
}

#[derive(Debug, Copy, Clone)]
pub struct UndoCache {
    pub slices: ColorContainer<DirectionContainer<slice_pattern::SlicePattern>>,
    pub changed: MoveArtifact,
    pub bitmaps: ColorContainer<DirectionContainer<u16>>,
    indexes: ColorContainer<PatternIndex>,
    five_pos: ColorContainer<[MaybePos; 2]>,
    candidate_overline_field: Bitfield,
    candidate_forbidden_field: Bitfield,
    forbidden_field: Bitfield,
}

impl UndoCache {
    pub const EMPTY: Self = Self {
        slices: ColorContainer::splat(DirectionContainer::splat(slice_pattern::SlicePattern::EMPTY)),
        changed: MoveArtifact::EMPTY,
        bitmaps: ColorContainer::splat(DirectionContainer::splat(0)),
        indexes: ColorContainer::splat(PatternIndex::EMPTY),
        five_pos: ColorContainer::splat([MaybePos::NONE; 2]),
        candidate_overline_field: Bitfield::ZERO_FILLED,
        candidate_forbidden_field: Bitfield::ZERO_FILLED,
        forbidden_field: Bitfield::ZERO_FILLED,
    };
}

impl<const R: RuleKind> Board<R> {
    pub fn is_pos_empty(&self, pos: Pos) -> bool {
        self.hot_field.is_cold(pos)
    }

    pub fn is_legal_move(&self, pos: Pos) -> bool {
        match (R, self.player_color) {
            (RuleKind::Renju, Color::Black) => self.is_pos_empty(pos) && !self.patterns.is_forbidden(pos),
            _ => self.is_pos_empty(pos)
        }
    }

    pub fn legal_field(&self, color: Color) -> Bitfield {
        match (R, color) {
            (RuleKind::Renju, Color::Black) => !(self.hot_field | self.patterns.forbidden_field),
            _ => !self.hot_field
        }
    }

    pub fn stone_kind(&self, pos: Pos) -> Option<Color> {
        self.hot_field.is_hot(pos).then(||
            if self.stone_fields[Color::Black].is_hot(pos) {
                Color::Black
            } else {
                Color::White
            }
        )
    }

    pub fn set(mut self, pos: Pos) -> Self {
        self.set_mut::<()>(pos);
        self
    }

    pub fn unset(mut self, pos: Pos) -> Self {
        self.unset_mut::<()>(pos);
        self
    }

    pub fn pass(mut self) -> Self {
        self.pass_mut();
        self
    }

    fn add_stone(&mut self, color: Color, pos: Pos) {
        self.stones += 1;
        self.hot_field.set(pos);
        self.stone_fields[color].set(pos);
        self.hash_key = self.hash_key.set(color, pos);
    }

    fn undo_stone(&mut self, pos: Pos) {
        self.player_color = !self.player_color;
        self.stones -= 1;
        self.hot_field.unset(pos);
        self.stone_fields[self.player_color].unset(pos);
        self.hash_key = self.hash_key.set(self.player_color, pos);
    }

    pub fn set_mut<U: IncrementalUpdate>(&mut self, pos: Pos) -> U {
        self.add_stone(self.player_color, pos);
        let result = self.incremental_update::<{ MoveType::Set }, U>(pos);
        self.player_color = !self.player_color;

        result
    }

    pub fn unset_mut<U: IncrementalUpdate>(&mut self, pos: Pos) -> U {
        self.undo_stone(pos);
        self.incremental_update::<{ MoveType::Unset }, U>(pos)
    }

    pub fn restore_mut(&mut self, pos: Pos, cache: &UndoCache) -> MoveArtifact {
        self.undo_stone(pos);
        self.restore_update(pos, cache)
    }

    pub fn pass_mut(&mut self) {
        self.hash_key = self.hash_key.switch();

        self.player_color = !self.player_color;
    }

    pub fn unpass_mut(&mut self) {
        self.player_color = !self.player_color;

        self.hash_key = self.hash_key.switch();
    }

    pub fn batch_set_mut(&mut self, moves: &[MaybePos]) {
        let mut player = self.player_color;

        for &pos in moves {
            if let Some(pos) = pos.ok() {
                self.slices.set(player, pos);
                self.add_stone(player, pos);
            } else {
                self.hash_key = self.hash_key.switch();
            }

            player = !player;
        }

        self.player_color = player;

        self.full_update();
    }

    pub fn batch_set_each_color_mut(&mut self, stones: ColorContainer<Bitfield>, player: Color) {
        let mut hash_player = self.player_color;

        for (color, bitfield) in stones.iter() {
            for pos in bitfield.iter_hot_pos() {
                self.slices.set(color, pos);
                self.add_stone(color, pos);
                hash_player = !hash_player;
            }
        }

        if hash_player != player {
            self.hash_key = self.hash_key.switch();
        }

        self.player_color = player;

        self.full_update();
    }

    pub fn switch_player_mut(&mut self) {
        self.hash_key = self.hash_key.switch();

        self.player_color = !self.player_color;
    }

    fn incremental_update<const M: MoveType, U: IncrementalUpdate>(&mut self, pos: Pos) -> U {
        let mut update = U::EMPTY;
        update.record_patterns(&self.patterns);

        let mut artifact = MoveArtifact {
            positions: Bitfield::unit(pos),
            ..MoveArtifact::EMPTY
        };
        let overlines = self.patterns.candidate_overline_field;
        let forbidden = self.patterns.forbidden_field;

        macro_rules! update_by_slice_each_color {
            ($color:expr,$direction:expr,$slice:expr) => {
                update.record_slice::<R, { $color }, { $direction }>(&self.patterns, $slice);

                artifact.directions[$color][$direction] = match (
                    $slice.pattern_bitmap[$color] != 0,
                    $slice.has_potential_pattern::<{ $color }>(),
                ) {
                    (_, true) => self.patterns.update_pattern_with_slice::<{ $color }, { $direction }>(
                        $slice, &mut artifact.positions,
                    ),
                    (true, false) => self.patterns.clear_pattern_with_slice::<{ $color }, { $direction }>(
                        $slice, &mut artifact.positions,
                    ),
                    _ => 0
                };
            }
        }

        macro_rules! mutate_slice {
            ($slice:expr,$slice_idx:expr) => {{
                match M {
                    MoveType::Set => $slice.set_mut(self.player_color, $slice_idx),
                    MoveType::Unset => $slice.unset_mut(self.player_color, $slice_idx)
                }
            }};
        }

        let horizontal_slice = &mut self.slices.horizontal_slices[pos.row_usize()];
        mutate_slice!(horizontal_slice, pos.col());

        let vertical_slice = &mut self.slices.vertical_slices[pos.col_usize()];
        mutate_slice!(vertical_slice, pos.row());

        if let Some(ascending_slice) = self.slices.ascending_slice_mut(pos) {
            mutate_slice!(ascending_slice, pos.col() - ascending_slice.start_col);
        }

        if let Some(descending_slice) = self.slices.descending_slice_mut(pos) {
            mutate_slice!(descending_slice, pos.col() - descending_slice.start_col);
        }

        macro_rules! update_color {
            ($color:expr) => {{
                let horizontal_slice = &mut self.slices.horizontal_slices[pos.row_usize()];
                update_by_slice_each_color!($color, Direction::Horizontal, horizontal_slice);

                let vertical_slice = &mut self.slices.vertical_slices[pos.col_usize()];
                update_by_slice_each_color!($color, Direction::Vertical, vertical_slice);

                if let Some(ascending_slice) = self.slices.ascending_slice_mut(pos) {
                    update_by_slice_each_color!($color, Direction::Ascending, ascending_slice);
                }

                if let Some(descending_slice) = self.slices.descending_slice_mut(pos) {
                    update_by_slice_each_color!($color, Direction::Descending, descending_slice);
                }
            }};
        }

        update_color!(Color::Black);
        update_color!(Color::White);

        self.validate_patterns::<M>();

        if R == RuleKind::Renju {
            artifact.positions |= forbidden ^ self.patterns.forbidden_field;
            artifact.positions |= overlines ^ self.patterns.candidate_overline_field;
        }

        update.record_artifact(artifact);
        update
    }

    fn restore_update(&mut self, pos: Pos, cache: &UndoCache) -> MoveArtifact {
        macro_rules! restore_slice {
            ($slice:expr,$direction:expr,$slice_idx:expr) => {{
                let slice = $slice;
                slice.unset_mut(self.player_color, $slice_idx);
                self.patterns
                    .restore_pattern_with_slice::<{ Color::Black }, { $direction }>(slice, cache);
                self.patterns
                    .restore_pattern_with_slice::<{ Color::White }, { $direction }>(slice, cache);
            }};
        }

        restore_slice!(&mut self.slices.horizontal_slices[pos.row_usize()], Direction::Horizontal, pos.col());
        restore_slice!(&mut self.slices.vertical_slices[pos.col_usize()], Direction::Vertical, pos.row());
        if let Some(slice) = self.slices.ascending_slice_mut(pos) {
            let slice_idx = pos.col() - slice.start_col;
            restore_slice!(slice, Direction::Ascending, slice_idx);
        }
        if let Some(slice) = self.slices.descending_slice_mut(pos) {
            let slice_idx = pos.col() - slice.start_col;
            restore_slice!(slice, Direction::Descending, slice_idx);
        }

        self.patterns.indexes = cache.indexes;
        self.patterns.five_pos = cache.five_pos;
        self.patterns.candidate_overline_field = cache.candidate_overline_field;
        self.patterns.candidate_forbidden_field = cache.candidate_forbidden_field;
        self.patterns.forbidden_field = cache.forbidden_field;

        cache.changed
    }

    fn validate_patterns<const M: MoveType>(&mut self) {
        self.validate_five();

        if R == RuleKind::Renju {
            self.validate_overlines::<M>();
            self.validate_forbidden_moves();
        }
    }

    fn full_update(&mut self) {
        let mut positions = Bitfield::ZERO_FILLED;

        macro_rules! update_by_slice {
            ($slice:expr,$direction:expr) => {{
                if $slice.has_potential_pattern::<{ Color::Black }>() {
                    self.patterns.update_pattern_with_slice::<{ Color::Black }, { $direction }>($slice, &mut positions);
                }

                if $slice.has_potential_pattern::<{ Color::White }>() {
                    self.patterns.update_pattern_with_slice::<{ Color::White }, { $direction }>($slice, &mut positions);
                }
            }};
        }

        for horizontal_slice in self.slices.horizontal_slices.iter_mut() {
            update_by_slice!(horizontal_slice, Direction::Horizontal);
        }

        for vertical_slice in self.slices.vertical_slices.iter_mut() {
            update_by_slice!(vertical_slice, Direction::Vertical);
        }

        for ascending_slice in self.slices.ascending_slices.iter_mut() {
            update_by_slice!(ascending_slice, Direction::Ascending);
        }

        for descending_slice in self.slices.descending_slices.iter_mut() {
            update_by_slice!(descending_slice, Direction::Descending);
        }

        self.validate_patterns::<{ MoveType::Unset }>();
    }

    fn validate_five(&mut self) {
        for (color, [lo_five, hi_five]) in self.patterns.five_pos.clone().iter() {
            if hi_five.ok().is_none_or(|five|
                !self.patterns.field[color][five.idx_usize()].has_five()
            ) {
                self.patterns.five_pos[color][1] = MaybePos::NONE;
            }

            if lo_five.ok().is_none_or(|five|
                !self.patterns.field[color][five.idx_usize()].has_five()
            ) {
                self.patterns.five_pos[color][0] = self.patterns.five_pos[color][1];
                self.patterns.five_pos[color][1] = MaybePos::NONE;
            }
        }
    }

    fn validate_overlines<const M: MoveType>(&mut self) {
        if M == MoveType::Unset
            && self.player_color == Color::Black
            && !self.patterns.candidate_overline_field.is_empty()
        {
            for overline_pos in self.patterns.candidate_overline_field.clone().iter_hot_pos() {
                if !self.slices.simulate_set_slices(Color::Black, overline_pos)
                    .into_iter()
                    .any(slice_pattern::contains_overline)
                {
                    self.patterns.candidate_overline_field.unset(overline_pos);
                }
            }
        }
    }

    fn validate_forbidden_moves(&mut self) {
        for root_pos in self.patterns.candidate_forbidden_field.clone().iter_hot_pos() {
            let pattern = self.patterns.field[Color::Black][root_pos.idx_usize()];

            let mark_forbidden: bool;
            let delete_candidate: bool;

            if pattern.has_five() {
                mark_forbidden = false;
                delete_candidate = false;
            } else if pattern.has_any_fours() || self.patterns.candidate_overline_field.is_hot(root_pos) {
                mark_forbidden = true;
                delete_candidate = false;
            } else if pattern.has_open_threes() {
                if self.is_valid_double_three(ValidateThreeRoot { root_pos }) {
                    mark_forbidden = true;
                    delete_candidate = false;
                } else {
                    mark_forbidden = false;
                    delete_candidate = false;
                }
            } else {
                mark_forbidden = false;
                delete_candidate = true;
            }

            if mark_forbidden {
                self.patterns.forbidden_field.set(root_pos);
            } else {
                self.patterns.forbidden_field.unset(root_pos);
            }

            if delete_candidate {
                self.patterns.candidate_forbidden_field.unset(root_pos);
            }
        }
    }

    fn is_invalid_three_component<C: ValidateThreeContext>(&self, context: C, direction: Direction, offset: isize) -> Option<bool> {
        let pos = context.parent_pos().directional_offset_unchecked(direction, offset);

        let pattern = self.patterns.field[Color::Black][pos.idx_usize()];

        if !pattern.has_open_three_at(direction) // non-three
            || pattern.has_any_four() // double-four
            || pattern.has_five() // five
            || context.override_contains(pos) // double-four or recursive
            || self.patterns.candidate_overline_field.is_hot(pos) // overline
        {
            Some(true)
        } else if pattern.count_open_three() < 3 { // not nested three
            Some(false)
        } else { // nested three
            None
        }
    }

    #[cold]
    fn is_nested_invalid_three_component<C: ValidateThreeContext>(&self, context: C, direction: Direction, offset: isize) -> bool {
        let pos = context.parent_pos().directional_offset_unchecked(direction, offset);

        self.is_valid_double_three(ValidateThreeNode {
            overrides: self.update_four_overrides(context, direction, pos),
            parent_direction: direction,
            parent_pos: pos,
        })
    }

    fn has_invalid_three_component(&self, context: impl ValidateThreeContext, direction: Direction, offset: isize) -> bool {
        self.is_invalid_three_component(context, direction, offset)
            .unwrap_or_else(|| self.is_nested_invalid_three_component(context, direction, offset))
    }

    fn has_invalid_three_components(&self, context: impl ValidateThreeContext, direction: Direction, offsets: [isize; 2]) -> bool {
        match (
            self.is_invalid_three_component(context, direction, offsets[0]),
            self.is_invalid_three_component(context, direction, offsets[1]),
        ) {
            (Some(false), _) | (_, Some(false)) => false,
            (left_result, right_result) => {
                left_result.unwrap_or_else(||
                    self.is_nested_invalid_three_component(context, direction, offsets[0])
                ) && right_result.unwrap_or_else(||
                    self.is_nested_invalid_three_component(context, direction, offsets[1])
                )
            }
        }
    }

    fn is_valid_double_three<C: ValidateThreeContext>(&self, context: C) -> bool {
        let pos = context.parent_pos();
        let pattern_unit = self.patterns.field[Color::Black][pos.idx_usize()];

        let mut total_threes = if C::IS_ROOT {
            pattern_unit.count_open_three()
        } else {
            pattern_unit.count_open_three() - 1
        };

        for direction in pattern_unit.iter_three_directions() {
            if context.is_parent_direction(direction) {
                continue;
            }

            if match self.slices.calculate_window::<5>(Color::Black, direction, pos).0 {
                /* .VOO. */ 0b11000 => self.has_invalid_three_components(context, direction, [-1, 3]),
                /* .OOV. */ 0b00011 => self.has_invalid_three_components(context, direction, [-3, 1]),
                /* V.OO  */ 0b10000 => self.has_invalid_three_component(context, direction, 1),
                /* OO.V  */ 0b00001 => self.has_invalid_three_component(context, direction, -1),
                /* VO.O  */ 0b01000 => self.has_invalid_three_component(context, direction, 2),
                /* .OVO. */ 0b01010 => self.has_invalid_three_components(context, direction, [-2, 2]),
                /* O.OV  */ 0b00010 => self.has_invalid_three_component(context, direction, -2),
                /* OV.O  */ 0b10010 => self.has_invalid_three_component(context, direction, 1),
                /* O.VO  */ 0b01001 => self.has_invalid_three_component(context, direction, -1),
                _ => unreachable!()
            } {
                if total_threes < 3 {
                    return false;
                }

                total_threes -= 1;
            }
        }

        true
    }

    fn update_four_overrides(&self, context: impl ValidateThreeContext, direction_from: Direction, next_pos: Pos) -> SetOverrides {
        let mut overrides = context.branch_overrides();
        let pos = context.parent_pos();
        let pattern = self.patterns.field[Color::Black][pos.idx_usize()];

        for direction in pattern.iter_three_directions() {
            if direction == direction_from || context.is_parent_direction(direction) {
                continue;
            }

            self.update_four_overrides_each_direction(&mut overrides, direction, pos);
        }

        for direction in pattern.iter_potential_four_directions() {
            if direction == direction_from {
                continue;
            }

            let (stones, blocks) = self.slices.calculate_window::<11>(Color::Black, direction, pos);
            let stones = stones | 0b100000;

            for shift in 0 .. 5 {
                if (blocks >> shift) & 0b0111110 != 0 {
                    continue;
                }

                let offsets = match (stones >> shift) & 0b1111111 {
                    /* !..OOO! */ 0b0111000 => [1, 2],
                    /* !.O.OO! */ 0b0110100 => [1, 3],
                    /* !.OO.O! */ 0b0101100 => [1, 4],
                    /* !.OOO.! */ 0b0011100 => [1, 5],
                    /* !O..OO! */ 0b0110010 => [2, 3],
                    /* !O.O.O! */ 0b0101010 => [2, 4],
                    /* !O.OO.! */ 0b0011010 => [2, 5],
                    /* !OO..O! */ 0b0100110 => [3, 4],
                    /* !OO.O.! */ 0b0010110 => [3, 5],
                    /* !OOO..! */ 0b0001110 => [4, 5],
                    _ => continue
                };

                overrides.set_with_directional_offsets(pos, direction, offsets.map(|offset| offset + shift - 5));
            }
        }

        overrides.bitfield.set(next_pos);

        overrides
    }

    fn update_four_overrides_each_direction(&self, overrides: &mut SetOverrides, direction: Direction, pos: Pos) {
        match self.slices.calculate_window::<5>(Color::Black, direction, pos).0 {
            /* .VOO.  */ 0b11000 => overrides.set_with_directional_offsets(pos, direction, [-1, 3]),
            /* .OOV.  */ 0b00011 => overrides.set_with_directional_offsets(pos, direction, [-3, 1]),
            /* .V.OO. */ 0b10000 => overrides.set_with_directional_offsets(pos, direction, [-1, 1, 3]),
            /* .OO.V. */ 0b00001 => overrides.set_with_directional_offsets(pos, direction, [-3, -1, 1]),
            /* .VO.O. */ 0b01000 => overrides.set_with_directional_offsets(pos, direction, [-1, 2, 4]),
            /* .OVO.  */ 0b01010 => overrides.set_with_directional_offsets(pos, direction, [-2, 2]),
            /* .O.OV. */ 0b00010 => overrides.set_with_directional_offsets(pos, direction, [-4, -2, 1]),
            /* .OV.O. */ 0b10010 => overrides.set_with_directional_offsets(pos, direction, [-2, 1, 3]),
            /* .O.VO. */ 0b01001 => overrides.set_with_directional_offsets(pos, direction, [-3, -1, 2]),
            _ => unreachable!()
        }
    }

    pub fn closed_four_response(&self, color: Color, pos: Pos, direction: Direction) -> Option<Pos> {
        debug_assert!(self.patterns.field[color][pos.idx_usize()].has_at::<CLOSED_FOUR_SINGLE>(direction));

        let (stones, blocks) = self.slices.calculate_window::<11>(color, direction, pos);

        let five_idx = slice_pattern::match_five_positions::<R>(stones | 0b100000, blocks, color).lowest_one()?;

        Some(pos.directional_offset_unchecked(direction, five_idx as isize - 5))
    }
}

pub trait IncrementalUpdate {
    const EMPTY: Self;

    fn record_patterns<const R: RuleKind>(&mut self, _: &Patterns<R>) {}

    #[inline(always)]
    fn record_slice<const R: RuleKind, const C: Color, const D: Direction>(
        &mut self, _: &Patterns<R>, _: &Slice,
    ) {}

    #[inline(always)]
    fn record_artifact(&mut self, _: MoveArtifact) {}
}

impl IncrementalUpdate for () {
    const EMPTY: Self = ();
}

impl IncrementalUpdate for MoveArtifact {
    const EMPTY: Self = Self {
        directions: ColorContainer::splat(DirectionContainer::splat(0)),
        positions: Bitfield::ZERO_FILLED,
    };

    #[inline(always)]
    fn record_artifact(&mut self, artifact: MoveArtifact) {
        *self = artifact;
    }
}

impl IncrementalUpdate for (MoveArtifact, UndoCache) {
    const EMPTY: Self = (MoveArtifact::EMPTY, UndoCache::EMPTY);

    fn record_patterns<const R: RuleKind>(&mut self, patterns: &Patterns<R>) {
        self.1.indexes = patterns.indexes;
        self.1.five_pos = patterns.five_pos;
        self.1.candidate_overline_field = patterns.candidate_overline_field;
        self.1.candidate_forbidden_field = patterns.candidate_forbidden_field;
        self.1.forbidden_field = patterns.forbidden_field;
    }

    #[inline(always)]
    fn record_slice<const R: RuleKind, const C: Color, const D: Direction>(
        &mut self, patterns: &Patterns<R>, slice: &Slice,
    ) {
        self.1.slices[C][D] = patterns.slices[C].get::<D>(slice.idx);
        self.1.bitmaps[C][D] = slice.pattern_bitmap[C];
    }

    #[inline(always)]
    fn record_artifact(&mut self, artifact: MoveArtifact) {
        self.0 = artifact;
        self.1.changed = artifact;
    }
}

trait ValidateThreeContext : Copy {
    const IS_ROOT: bool;

    fn parent_pos(&self) -> Pos;

    fn is_parent_direction(&self, direction: Direction) -> bool;

    fn branch_overrides(&self) -> SetOverrides;

    fn override_contains(&self, pos: Pos) -> bool;
}

#[derive(Copy, Clone)]
struct ValidateThreeRoot {
    root_pos: Pos
}

impl ValidateThreeContext for ValidateThreeRoot {
    const IS_ROOT: bool = true;

    fn parent_pos(&self) -> Pos {
        self.root_pos
    }

    fn is_parent_direction(&self, _: Direction) -> bool {
        false
    }

    fn branch_overrides(&self) -> SetOverrides {
        SetOverrides::new(self.root_pos)
    }

    fn override_contains(&self, _: Pos) -> bool {
        false
    }
}

#[derive(Copy, Clone)]
#[repr(align(8))]
struct ValidateThreeNode {
    overrides: SetOverrides,
    parent_direction: Direction,
    parent_pos: Pos,
}

impl ValidateThreeContext for ValidateThreeNode {
    const IS_ROOT: bool = false;

    fn parent_pos(&self) -> Pos {
        self.parent_pos
    }

    fn is_parent_direction(&self, direction: Direction) -> bool {
        self.parent_direction == direction
    }

    fn branch_overrides(&self) -> SetOverrides {
        self.overrides
    }

    fn override_contains(&self, pos: Pos) -> bool {
        self.overrides.bitfield.is_hot(pos)
    }
}

#[derive(Copy, Clone)]
pub struct SetOverrides {
    bitfield: Bitfield,
}

impl SetOverrides {
    fn new(root: Pos) -> Self {
        let mut bitfield = Bitfield::empty();

        bitfield.set(root);

        Self { bitfield }
    }

    fn set_with_directional_offsets<const N: usize>(&mut self, pos: Pos, direction: Direction, offsets: [isize; N]) {
        for offset in offsets {
            self.bitfield.set(pos.directional_offset_unchecked(direction, offset));
        }
    }
}
