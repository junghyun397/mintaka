use crate::game_state::GameState;
use crate::params;
use crate::utils::depth::Depth;
use rusty_renju::bitfield::Bitfield;
use rusty_renju::board::Board;
use rusty_renju::notation::color::{Color, ColorContainer};
use rusty_renju::notation::direction::Direction;
use rusty_renju::notation::pos::{self, MaybePos, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::pattern::{self, Pattern};
use rusty_renju::utils::empty::Empty;
#[cfg(feature = "serde")]
use serde_with::{As, Same};
use std::ops::{Deref, DerefMut};

pub const MAX_HISTORY_SCORE: i32 = params::HISTORY_RANGE - 1;
const RECENT_RANGE: i32 = 128;
const MAIN_DIVISOR: i16 = (params::HISTORY_RANGE / RECENT_RANGE) as i16;

#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct MainHistory(
    #[cfg_attr(feature = "serde", serde(with = "As::<[Same; pos::BOARD_SIZE]>"))]
    [HistoryEntry; pos::BOARD_SIZE],
);

#[derive(Debug, Copy, Clone, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct HistoryEntry {
    quiet_three_four: [i16; 3],
    threats: [[i8; 4]; 4],
}

#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct ContinuationHistory {
    #[cfg_attr(feature = "serde", serde(with = "As::<Box<[[Same; pos::BOARD_SIZE]; pos::BOARD_SIZE]>>"))]
    rows: Box<[[i8; pos::BOARD_SIZE]; pos::BOARD_SIZE]>,
}

#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HistoryTable {
    main: ColorContainer<MainHistory>,
    continuation_last: ColorContainer<ContinuationHistory>,
    continuation_previous: ColorContainer<ContinuationHistory>,
}

pub struct HistoryView<'a> {
    main: &'a [HistoryEntry; pos::BOARD_SIZE],
    continuation_last: &'a [i8; pos::BOARD_SIZE],
    continuation_previous: &'a [i8; pos::BOARD_SIZE],
}

impl Empty for HistoryTable {
    fn empty() -> Self {
        Self {
            main: ColorContainer::empty(),
            continuation_last: ColorContainer::empty(),
            continuation_previous: ColorContainer::empty(),
        }
    }
}

impl HistoryTable {
    pub fn view<const R: RuleKind>(&self, state: &GameState<R>) -> HistoryView<'_> {
        let [previous, last] = state.history.last_action_pair();

        HistoryView {
            main: &self.main[state.board.player],
            continuation_last: self.continuation_last[state.board.player].row(last),
            continuation_previous: self.continuation_previous[state.board.player].row(previous),
        }
    }

    pub fn update<const R: RuleKind>(
        &mut self, state: &GameState<R>, mut searched: Bitfield, best_move: Pos, depth: Depth,
    ) {
        let last_moves = state.history.last_action_pair();

        searched.unset(best_move);
        self.record(&state.board, best_move, last_moves, depth, 1);

        for pos in searched.iter_hot_pos() {
            self.record(&state.board, pos, last_moves, depth, -1);
        }
    }

    pub fn reward<const R: RuleKind>(&mut self, state: &GameState<R>, pos: Pos, depth: Depth) {
        self.record(&state.board, pos, state.history.last_action_pair(), depth, 1);
    }

    fn record<const R: RuleKind>(
        &mut self, board: &Board<R>, pos: Pos, [previous, last]: [MaybePos; 2], depth: Depth, sign: i32,
    ) {
        let idx = pos.idx_usize();
        let attack = board.patterns.field[board.player][idx];
        let defense = board.patterns.field[!board.player][idx];
        let entry = &mut self.main[board.player][idx];

        let bonus = (params::HT_BONUS_MUL * depth * depth).to_i32();

        update_gravity_score(&mut entry.quiet_three_four[quiet_three_four_index(attack)], sign * bonus);
        update_recent_score(&mut entry.threats[threat_index(defense)][threat_index(attack)], sign);

        self.continuation_last[board.player].update(last, pos, sign);
        self.continuation_previous[board.player].update(previous, pos, sign);
    }

    pub fn increase_age(&mut self) {
        fn age_scores(scores: &mut [i8]) {
            for score in scores {
                *score = (i16::from(*score) * 3 / 4) as i8;
            }
        }

        for color in Color::ALL {
            for entry in self.main[color].iter_mut() {
                for score in &mut entry.quiet_three_four {
                    *score = (f64::from(*score) * params::HT_AGEING_MUL) as i16;
                }

                age_scores(entry.threats.as_flattened_mut());
            }

            age_scores(self.continuation_last[color].rows.as_flattened_mut());
            age_scores(self.continuation_previous[color].rows.as_flattened_mut());
        }
    }
}

impl HistoryView<'_> {
    #[inline]
    pub fn score(&self, pos: Pos, attack: Pattern, defense: Pattern) -> (i16, i16) {
        let idx = pos.idx_usize();
        let entry = &self.main[idx];
        let main = entry.quiet_three_four[quiet_three_four_index(attack)];
        let threat = entry.threats[threat_index(defense)][threat_index(attack)];

        let last = i16::from(self.continuation_last[idx]);
        let previous = i16::from(self.continuation_previous[idx]);

        let continuation = 2 * last + previous;
        let recent = 3 * i16::from(threat) / 4;
        let bonus = (main / MAIN_DIVISOR + continuation + recent) / 2;

        (main, bonus)
    }
}

impl Empty for MainHistory {
    fn empty() -> Self {
        Self([HistoryEntry::default(); pos::BOARD_SIZE])
    }
}

impl Deref for MainHistory {
    type Target = [HistoryEntry; pos::BOARD_SIZE];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for MainHistory {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Empty for ContinuationHistory {
    fn empty() -> Self {
        Self { rows: Box::new([[0; pos::BOARD_SIZE]; pos::BOARD_SIZE]) }
    }
}

impl ContinuationHistory {
    fn row(&self, anchor: MaybePos) -> &[i8; pos::BOARD_SIZE] {
        if let Some(pos) = anchor.ok() {
            &self.rows[pos.idx_usize()]
        } else {
            &[0; pos::BOARD_SIZE]
        }
    }

    fn update(&mut self, anchor: MaybePos, pos: Pos, sign: i32) {
        if let Some(anchor) = anchor.ok() {
            update_recent_score(&mut self.rows[anchor.idx_usize()][pos.idx_usize()], sign);
        }
    }
}

fn quiet_three_four_index(pattern: Pattern) -> usize {
    if pattern.has_open_three() {
        1
    } else if pattern.has_any_four() {
        2
    } else {
        0
    }
}

fn threat_index(pattern: Pattern) -> usize {
    usize::from(
        (pattern[Direction::Horizontal] | pattern[Direction::Vertical])
            & pattern::LOWER_THREAT != 0
    ) | (
        usize::from(
            (pattern[Direction::Ascending] | pattern[Direction::Descending])
                & pattern::LOWER_THREAT != 0
        ) << 1
    )
}

fn update_gravity_score(score: &mut i16, bonus: i32) {
    let bonus = bonus.clamp(-MAX_HISTORY_SCORE, MAX_HISTORY_SCORE);
    let current = i32::from(*score);

    *score = (current + bonus - current * bonus.abs() / MAX_HISTORY_SCORE) as i16;
}

fn update_recent_score(score: &mut i8, sign: i32) {
    let current = i32::from(*score);

    *score = (current + (sign * RECENT_RANGE - current) / 4) as i8;
}
