use rusty_renju::bitfield::Bitfield;
use rusty_renju::board::Board;
use rusty_renju::notation::color::Color;
use rusty_renju::notation::direction::Direction;
use rusty_renju::notation::pos::{MaybePos, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::{pattern, slice_statics};
use rusty_renju::notation::score::{MaybeScore, Score};
use crate::config::Config;
use crate::game_state::GameState;
use crate::search_statics;

pub fn find_immediate_win<const R: RuleKind>(config: &Config, state: &GameState<R>, ply: usize) -> (MaybeScore, MaybePos) {
    let mate_in_ply = |mate_in: usize, score: fn(usize) -> Score, pos: MaybePos| {
        if config.draw_in.is_some_and(|limit| state.len() + mate_in > limit as usize) {
            (Score::DRAW.into(), pos)
        } else {
            (score(ply + mate_in).into(), pos)
        }
    };

    // five
    if let Some(pos) = state.board.patterns.five_pos[state.board.player][0].ok() {
        return mate_in_ply(1, Score::win_in, pos.into())
    }

    let effective_fork_fours = state.board.patterns.effective_fork_four_field(state.board.player);

    // opponent-five
    if let five_pos = state.board.patterns.five_pos[!state.board.player]
        && let Some(pos) = five_pos[0].ok()
    {
        if R == RuleKind::Renju
            && !state.board.is_legal_move(pos)
        {
            return mate_in_ply(2, Score::lose_in, MaybePos::NONE)
        }

        if five_pos[1].is_some() {
            return mate_in_ply(2, Score::lose_in, pos.into())
        }

        if effective_fork_fours.is_hot(pos) {
            return mate_in_ply(3, Score::win_in, pos.into())
        }

        return (MaybeScore::NONE, pos.into())
    }

    // open-or-double-four
    if let Some(pos) = effective_fork_fours.first_pos() {
        return mate_in_ply(3, Score::win_in, pos.into());
    }

    // forbidden
    if R == RuleKind::Renju && state.board.player == Color::White
        && let Some(pos) = search_statics::find_forbidden_win(&state.board)
    {
        return mate_in_ply(3, Score::win_in, pos.into())
    }

    // three-four fork
    if let Some(pos) = state.board.patterns.effective_fork_three_four_field(state.board.player).iter_hot_pos()
        .find(|&attack| search_statics::find_three_four_response::<R, false>(&state.board, attack).is_some())
    {
        return mate_in_ply(5, Score::win_in, pos.into())
    }

    // double three
    if R != RuleKind::Renju || state.board.player == Color::White {
        let counter_fours = state.board.patterns.indexes[!state.board.player].fours();
        let mut candidates = state.board.patterns.indexes[state.board.player].open_threes;

        if !counter_fours.is_empty() {
            candidates &= state.board.patterns.indexes[!state.board.player].open_fours;
            if candidates.is_empty() || counter_fours.count_hots() != 3 {
                return (MaybeScore::NONE, MaybePos::NONE)
            }
        }

        if let Some(pos) = candidates.iter_hot_pos()
            .find(|pos| state.board.patterns.field[state.board.player][pos.idx_usize()].has_open_threes())
        {
            return mate_in_ply(5, Score::win_in, pos.into())
        }
    }

    (MaybeScore::NONE, MaybePos::NONE)
}

pub fn find_forbidden_win<const R: RuleKind>(board: &Board<R>) -> Option<Pos> {
    let traps = board.patterns.indexes[Color::White].closed_fours & board.patterns.forbidden_field;

    traps.iter_hot_pos().find_map(|forbidden_pos| {
        let attack_direction = board.patterns.field[Color::White][forbidden_pos.idx_usize()]
            .iter_closed_four_directions().next()?;

        let attack = board.slices.closed_four_response::<R>(Color::White, forbidden_pos, attack_direction)?;
        let forbidden_pattern = board.patterns.field[Color::Black][forbidden_pos.idx_usize()];

        if board.patterns.candidate_overline_field.is_hot(forbidden_pos) {
            return Some(attack);
        }

        let blocks_four = forbidden_pattern.has_at::<{ pattern::CLOSED_FOUR_SINGLE }>(attack_direction)
            && board.patterns.field[Color::Black][attack.idx_usize()].has_at::<{ pattern::ANY_FOUR }>(attack_direction);

        if forbidden_pattern.count_any_four() >= 2 + blocks_four as u32 {
            return Some(attack);
        }

        forbidden_pattern.iter_three_directions()
            .filter(|&three_direction|
                three_direction != attack_direction
                    && has_valid_black_four_extension(board, forbidden_pos, three_direction, None)
            )
            .nth(1)
            .map(|_| attack)
    })
}

pub fn find_three_four_response<const R: RuleKind, const DEFENSE: bool>(board: &Board<R>, three_four_pos: Pos) -> Option<Pos> {
    let attacker = if DEFENSE { !board.player } else { board.player };
    let attack_direction = board.patterns.field[attacker][three_four_pos.idx_usize()].iter_closed_four_directions().next()?;
    let defense_pos = board.slices.closed_four_response::<R>(attacker, three_four_pos, attack_direction)?;
    let defense_pattern = board.patterns.field[!attacker][defense_pos.idx_usize()];

    if !DEFENSE && !(R == RuleKind::Renju && attacker == Color::Black) {
        return (!defense_pattern.has_any_four()).then_some(defense_pos);
    }

    if defense_pattern.has_open_four() || defense_pattern.has_any_fours() {
        return None;
    }

    let forced = defense_pattern.iter_closed_four_directions().next()
        .and_then(|defense_direction| {
            let response = board.slices.closed_four_response::<R>(!attacker, defense_pos, defense_direction)?;
            (response != three_four_pos).then_some(response)
        });

    if DEFENSE && forced.is_some() {
        return None;
    }

    if R != RuleKind::Renju || attacker != Color::Black {
        return Some(defense_pos);
    }

    board.patterns.field[attacker][three_four_pos.idx_usize()].iter_three_directions()
        .any(|three_direction|
            three_direction != attack_direction
                && has_valid_black_four_extension(board, three_four_pos, three_direction, forced)
        )
        .then_some(defense_pos)
}

pub fn find_counter_four_responses<const R: RuleKind, const C: Color>(board: &Board<R>, defense: Pos) -> Bitfield {
    let pattern = board.patterns.field[C][defense.idx_usize()];
    let mut responses = Bitfield::ZERO_FILLED;

    for direction in Direction::ALL {
        if pattern.has_at::<{ pattern::OPEN_THREE | pattern::POTENTIAL_FOUR | pattern::ANY_FOUR }>(direction) {
            board.add_four_extensions::<C>(defense, direction, &mut responses);
        }
    }

    responses
}

fn has_valid_black_four_extension<const R: RuleKind>(
    board: &Board<R>, origin: Pos, direction: Direction, forced: Option<Pos>,
) -> bool {
    let stones = board.slices.calculate_window::<5>(Color::Black, direction, origin).0 as usize;
    let mut extensions = slice_statics::BLACK_THREE_BLOCK_EXTENSION_LUT[slice_statics::EXTENSION][stones];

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
