use crate::config::Config;
use rusty_renju::bitfield::Bitfield;
use rusty_renju::board::Board;
use rusty_renju::game_state::GameState;
use rusty_renju::notation::color::Color;
use rusty_renju::notation::direction::Direction;
use rusty_renju::notation::pos::{MaybePos, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::notation::score::{MaybeScore, Score};
use rusty_renju::{pattern, slice_statics};

fn mate_in_ply<const R: RuleKind>(
    config: &Config, state: &GameState<R>, ply: usize,
    mate_in: usize, score: fn(usize) -> Score, pos: MaybePos,
) -> (MaybeScore, MaybePos) {
    if config.draw_in.is_some_and(|limit| state.len() + mate_in > limit as usize) {
        (Score::DRAW.into(), pos)
    } else {
        (score(ply + mate_in).into(), pos)
    }
}

pub fn find_immediate_win<const R: RuleKind>(config: &Config, state: &GameState<R>, ply: usize) -> (MaybeScore, MaybePos) {
    // five
    if let Some(pos) = state.board.patterns.five_pos[state.board.player][0].ok() {
        return mate_in_ply(config, state, ply, 1, Score::win_in, pos.into())
    }

    // opponent-five
    if let five_pos = state.board.patterns.five_pos[!state.board.player]
        && let Some(pos) = five_pos[0].ok()
    {
        if state.board.is_player_renju_black() && !state.board.is_legal_move(pos) {
            return mate_in_ply(config, state, ply, 2, Score::lose_in, MaybePos::NONE)
        }

        if five_pos[1].is_some() {
            return mate_in_ply(config, state, ply, 2, Score::lose_in, pos.into())
        }

        if state.board.patterns.field[state.board.player][pos.idx_usize()]
            .has_fork_four::<R>(state.board.player)
        {
            return mate_in_ply(config, state, ply, 3, Score::win_in, pos.into())
        }

        return (MaybeScore::NONE, pos.into())
    }

    // open-or-double-four
    if let Some(pos) = state.board.patterns.effective_fork_four_field(state.board.player).first_pos() {
        return mate_in_ply(config, state, ply, 3, Score::win_in, pos.into());
    }

    let possible_fork = if state.board.is_player_renju_black() {
        state.board.patterns.fork_three_four_field(Color::Black)
    } else if state.board.is_opponent_renju_black() {
        state.board.patterns.indexes[Color::White].open_threes
            | (state.board.patterns.indexes[Color::White].closed_fours & state.board.patterns.forbidden_field)
    } else {
        state.board.patterns.indexes[state.board.player].open_threes
    };

    if !possible_fork.is_empty() {
        return match state.board.player {
            Color::Black => find_fork_win::<R, { Color::Black }>(config, state, ply),
            Color::White => find_fork_win::<R, { Color::White }>(config, state, ply),
        }
    }

    (MaybeScore::NONE, MaybePos::NONE)
}

#[inline(never)]
fn find_fork_win<const R: RuleKind, const C: Color>(
    config: &Config, state: &GameState<R>, ply: usize,
) -> (MaybeScore, MaybePos) {
    // forbidden
    if R == RuleKind::Renju && C == Color::White
        && let Some(pos) = find_forbidden_win(&state.board)
    {
        return mate_in_ply(config, state, ply, 3, Score::win_in, pos.into())
    }

    // three-four fork
    if let Some(pos) = state.board.patterns.effective_fork_three_four_field(C).iter_hot_pos()
        .find(|&attack| find_three_four_response::<R, false>(&state.board, C, attack).is_some())
    {
        return mate_in_ply(config, state, ply, 5, Score::win_in, pos.into())
    }

    // double three
    if R != RuleKind::Renju || C != Color::Black {
        let mut candidates = state.board.patterns.indexes[C].open_threes;

        if let Some(counter_fours) = state.board.patterns.indexes[!C].fours().ok() {
            candidates &= state.board.patterns.indexes[!C].open_fours;

            if candidates.is_empty() || counter_fours.count_hots() != 3 {
                return (MaybeScore::NONE, MaybePos::NONE)
            }
        }

        if let Some(pos) = candidates.iter_hot_pos()
            .find(|pos| state.board.patterns.field[C][pos.idx_usize()].has_open_threes())
        {
            return mate_in_ply(config, state, ply, 5, Score::win_in, pos.into())
        }
    }

    (MaybeScore::NONE, MaybePos::NONE)
}

pub fn find_forbidden_win<const R: RuleKind>(board: &Board<R>) -> Option<Pos> {
    let traps = board.patterns.indexes[Color::White].closed_fours & board.patterns.forbidden_field;

    traps.iter_hot_pos().find_map(|forbidden_pos| {
        let (attack_direction, attack) = find_closed_four_response(board, Color::White, forbidden_pos)?;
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

pub fn find_fork_four_responses<const R: RuleKind>(board: &Board<R>, fork_four_pos: Pos) -> Option<Bitfield> {
    if board.is_opponent_renju_black()
        && board.patterns.candidate_forbidden_field.is_hot(fork_four_pos)
    {
        return None;
    }

    let pattern = board.patterns.field[!board.player][fork_four_pos.idx_usize()];
    let mut responses = Bitfield::unit(fork_four_pos);

    for direction in Direction::ALL {
        if !pattern.has_at::<{ pattern::ANY_FOUR }>(direction) {
            continue;
        }

        for pos in board.slices.four_responses::<R>(!board.player, fork_four_pos, direction) {
            if let Some(pos) = pos.ok() {
                responses.set(pos);
            }
        }
    }

    if !board.is_opponent_renju_black() && responses.count_hots() > 3 {
        return Some(Bitfield::unit(fork_four_pos));
    }

    Some(responses)
}

pub fn find_three_four_response<const R: RuleKind, const DEFENSE: bool>(
    board: &Board<R>, attacker: Color, three_four_pos: Pos,
) -> Option<Pos> {
    let renju_black = R == RuleKind::Renju && attacker == Color::Black;

    let (attack_direction, defense_pos) = find_closed_four_response(board, attacker, three_four_pos)?;
    let defense_pattern = board.patterns.field[!attacker][defense_pos.idx_usize()];

    if !DEFENSE && !renju_black {
        return (!defense_pattern.has_any_four()).then_some(defense_pos);
    }

    if defense_pattern.has_open_four() || defense_pattern.has_any_fours() {
        return None;
    }

    let forced = find_closed_four_response(board, !attacker, defense_pos)
        .map(|(_, response)| response)
        .filter(|&response| response != three_four_pos);

    if DEFENSE && forced.is_some() {
        return None;
    }

    if renju_black {
        board.patterns.field[attacker][three_four_pos.idx_usize()].iter_three_directions()
            .any(|three_direction|
                three_direction != attack_direction
                    && has_valid_black_four_extension(board, three_four_pos, three_direction, forced)
            )
            .then_some(defense_pos)
    } else {
        Some(defense_pos)
    }
}

pub fn find_forbidden_forks<const R: RuleKind>(board: &Board<R>) -> Bitfield {
    board.patterns.forbidden_field & board.patterns.indexes[Color::White].fours()
}

fn find_closed_four_response<const R: RuleKind>(board: &Board<R>, color: Color, closed_four_pos: Pos) -> Option<(Direction, Pos)> {
    let direction = board.patterns.field[color][closed_four_pos.idx_usize()].iter_closed_four_directions().next()?;
    let response = board.slices.closed_four_response::<R>(color, closed_four_pos, direction)?;

    Some((direction, response))
}

pub fn find_four_extensions_from<const R: RuleKind>(board: &Board<R>, color: Color, pos: Pos) -> Bitfield {
    let pattern = board.patterns.field[color][pos.idx_usize()];
    let mut responses = Bitfield::ZERO_FILLED;

    for direction in Direction::ALL {
        if pattern.has_at::<{ pattern::OPEN_THREE | pattern::POTENTIAL_FOUR | pattern::ANY_FOUR }>(direction) {
            board.add_four_extensions(color, pos, direction, &mut responses);
        }
    }

    responses
}

fn has_valid_black_four_extension<const R: RuleKind>(board: &Board<R>, origin: Pos, direction: Direction, forced: Option<Pos>) -> bool {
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
