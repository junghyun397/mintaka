use crate::eval::pattern_ordering;
use crate::game_state::GameState;
use crate::movegen::move_list::{EndgameMoveEntry, EndgameMoveList, MainMoveEntry, MainMoveList};
use crate::search_endgame::ThreatSearchKind;
use crate::thread_data::ThreadData;
use crate::thread_type::ThreadType;
use rusty_renju::bitfield::{Bitfield, build_imprint_mask_lut};
use rusty_renju::board::Board;
use rusty_renju::notation::color::Color;
use rusty_renju::notation::direction::Direction;
use rusty_renju::notation::pos;
use rusty_renju::notation::pos::Pos;
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::notation::score::Score;
use rusty_renju::pattern;
use rusty_renju::slice::Slice;
use rusty_renju::utils::empty::Empty;

pub const TT_MOVE_SCORE: i16 = Score::MATE.value_i32() as i16 - 300;

const KILLER_BONUS: i16 = 64;
const TACTICAL_HISTORY_DIVISOR: i16 = 64;
const RESPONSE_HISTORY_DIVISOR: i16 = 128;
const QUIET_HISTORY_DIVISOR: i16 = 512;
#[cfg(feature = "neural-eval")]
const POLICY_HISTORY_DIVISOR: i16 = 128;

pub fn three_four_responses<const R: RuleKind>(board: &Board<R>, threats: Bitfield) -> Option<Bitfield> {
    let attacker = !board.player;
    let attacks = &board.patterns.indexes[attacker];
    let mut responses = threats | attacks.open_threes | attacks.fours()
        | board.patterns.indexes[board.player].closed_fours;

    let mut requires_defense = false;

    for threat in threats.iter_hot_pos() {
        let pattern = board.patterns.field[attacker][threat.idx_usize()];
        let direction = pattern.iter_closed_four_directions().next()?;
        let defense = board.closed_four_response(attacker, threat, direction)?;

        if requires_three_four_defense(board, threat, defense) {
            requires_defense = true;

            responses |= match board.player {
                Color::Black => counter_four_responses::<R, { Color::Black }>(board, defense),
                Color::White => counter_four_responses::<R, { Color::White }>(board, defense),
            };
        }

        for direction in pattern.iter_three_directions() {
            let slice = board.slices.access_slice_unchecked(direction, threat);
            let index = slice.calculate_slice_idx(direction, threat);
            let mut blocks = three_blocks::<R>(slice, attacker, index);

            while blocks != 0 {
                let offset = blocks.trailing_zeros() as isize;
                responses.set(slice.start_pos.directional_offset_unchecked(direction, offset));
                blocks &= blocks - 1;
            }
        }
    }

    requires_defense.then(|| responses & board.legal_field(board.player))
}

fn three_blocks<const R: RuleKind>(slice: &Slice, attacker: Color, index: usize) -> u16 {
    let stones = slice.stones[attacker] | (1 << index);
    let blockers = slice.stones[!attacker];
    let maybe_forbidden = R == RuleKind::Renju && attacker == Color::Black;
    let mut responses = 0;

    for start in index.saturating_sub(4) .. index.min(slice.length as usize - 5) {
        let window = 0b111111 << start;
        let ends = 0b100001 << start;

        if blockers & window != 0 || stones & ends != 0 || (stones & window).count_ones() != 3 {
            continue;
        }

        if responses == 0 || maybe_forbidden {
            responses |= window;
        } else {
            responses &= window;
        }
    }

    responses & !stones
}

fn requires_three_four_defense<const R: RuleKind>(board: &Board<R>, attack: Pos, defense: Pos) -> bool {
    let defender = board.player;
    let check_black_followup = R == RuleKind::Renju && defender == Color::White;

    if !check_black_followup && !board.patterns.field[defender][defense.idx_usize()].has_any_four() {
        return true;
    }

    let mut after = board.pass();
    after.set_mut::<()>(attack);

    if after.patterns.field[defender][defense.idx_usize()].has_any_four() {
        return false;
    }

    if !check_black_followup {
        return true;
    }

    after.set_mut::<()>(defense);
    let open_fours = after.patterns.indexes[Color::Black].open_fours;
    !(open_fours & !after.patterns.candidate_forbidden_field).is_empty()
}

fn counter_four_responses<const R: RuleKind, const C: Color>(board: &Board<R>, defense: Pos) -> Bitfield {
    let slices = &board.slices;
    let horizontal = slices.horizontal_slices[defense.row_usize()];
    let vertical = slices.vertical_slices[defense.col_usize()];

    let mut responses = counter_four_responses_in_slice::<R, C, { Direction::Horizontal }>(horizontal, defense)
        | counter_four_responses_in_slice::<R, C, { Direction::Vertical }>(vertical, defense);

    if let Some(slice) = slices.ascending_slice(defense) {
        responses |= counter_four_responses_in_slice::<R, C, { Direction::Ascending }>(*slice, defense);
    }

    if let Some(slice) = slices.descending_slice(defense) {
        responses |= counter_four_responses_in_slice::<R, C, { Direction::Descending }>(*slice, defense);
    }

    responses & !board.hot_field
}

fn counter_four_responses_in_slice<const R: RuleKind, const C: Color, const D: Direction>(
    mut slice: Slice, defense: Pos,
) -> Bitfield {
    let index = slice.calculate_slice_idx(D, defense);
    slice.set_mut(C, index as u8);

    let patterns = slice.calculate_slice_pattern::<R, C>().patterns;
    let mut responses = Bitfield::ZERO_FILLED;

    for index in 0 .. slice.length {
        let bits = (patterns >> (index as usize * 8)) as u8;
        if bits & pattern::ANY_FOUR != 0 {
            responses.set(slice.start_pos.directional_offset_unchecked(D, index as isize));
        }
    }

    responses
}

static ENDGAME_MOVEGEN_IMPRINT_MASK_LUT: [Bitfield; pos::BOARD_SIZE] = build_imprint_mask_lut([
    0b100010001,
    0b010010010,
    0b001111100,
    0b001111100,
    0b111101111,
    0b001111100,
    0b001111100,
    0b010010010,
    0b100010001,
]);

pub fn generate_full_endgame_moves<const R: RuleKind, const T: ThreatSearchKind>(
    state: &GameState<R>,
) -> EndgameMoveList {
    let mut moves = EndgameMoveList::empty();

    let indexes = &state.board.patterns.indexes[state.board.player];
    let mut field = indexes.fours();

    if T == ThreatSearchKind::VCT {
        field |= indexes.open_threes;
    }

    for pos in field.iter_hot_pos() {
        moves.push(EndgameMoveEntry { pos, score: 0 });
    }

    moves
}

pub fn generate_endgame_moves<const R: RuleKind, const T: ThreatSearchKind, const FILTER: u8>(
    state: &GameState<R>,
    recent_four: Pos,
) -> EndgameMoveList {
    let mut moves = EndgameMoveList::empty();

    let indexes = &state.board.patterns.indexes[state.board.player];
    let mut field = indexes.fours();

    if T == ThreatSearchKind::VCT {
        field |= indexes.open_threes;
    }

    field &= ENDGAME_MOVEGEN_IMPRINT_MASK_LUT[recent_four.idx_usize()];

    for pos in field.iter_hot_pos() {
        if FILTER != 0
            && !state.board.patterns.field[state.board.player][pos.idx_usize()].has::<FILTER>()
        {
            continue;
        }

        moves.push(EndgameMoveEntry {
            pos,
            score: pattern_ordering::score(&state.board, pos),
        });
    }

    moves
}

pub fn generate_moves<const R: RuleKind, const ON_THREAT: bool>(
    buffer: &mut MainMoveList,
    td: &mut ThreadData<R, impl ThreadType>,
    state: &GameState<R>,
    field: Bitfield,
    use_policy: bool,
) {
    fn pattern_scores<const R: RuleKind, const ON_THREAT: bool>(
        board: &Board<R>, pos: Pos, is_tactical: bool,
        (history_score, continuation_bonus, threat_bonus): (i16, i16, i16),
    ) -> (i16, i16) {
        let divisor = if !is_tactical {
            QUIET_HISTORY_DIVISOR
        } else if ON_THREAT {
            RESPONSE_HISTORY_DIVISOR
        } else {
            TACTICAL_HISTORY_DIVISOR
        };

        let score = pattern_ordering::score(board, pos) + history_score / divisor + continuation_bonus;
        (score, threat_bonus)
    }

    #[cfg(feature = "neural-eval")]
    let policy = use_policy.then(|| td.evaluator.policy(&state.board));
    #[cfg(not(feature = "neural-eval"))]
    let _ = use_policy;

    let color = state.board.player;
    let player_patterns = &state.board.patterns.field[color];
    let opponent_patterns = &state.board.patterns.field[!color];

    let history = td.ht.view(state);
    let killers = td.killers[td.ply];

    for pos in field.iter_hot_pos() {
        let idx = pos.idx_usize();
        let player_pattern = player_patterns[idx];
        let is_tactical = player_pattern.is_tactical();

        let history_scores = if !ON_THREAT || player_pattern.has_closed_four() {
            history.scores(pos, player_pattern, opponent_patterns[idx])
        } else {
            (0, 0, 0)
        };

        #[cfg(feature = "neural-eval")]
        let (score, ordering_bonus) = if let Some(policy) = &policy {
            let (history_score, continuation_bonus, threat_bonus) = history_scores;
            let history_bonus = history_score / POLICY_HISTORY_DIVISOR + continuation_bonus + threat_bonus;
            (3 * policy.score(pos) + history_bonus / 2, 0)
        } else {
            pattern_scores::<R, ON_THREAT>(&state.board, pos, is_tactical, history_scores)
        };
        #[cfg(not(feature = "neural-eval"))]
        let (score, ordering_bonus) = pattern_scores::<R, ON_THREAT>(&state.board, pos, is_tactical, history_scores);

        let killer_bonus = if killers.contains(&pos.into()) { KILLER_BONUS } else { 0 };

        let lp_quiet = !ON_THREAT
            && !is_tactical
            && !opponent_patterns[idx].has_open_three();

        buffer.push(MainMoveEntry {
            pos,
            score,
            history_score: Some(history_scores.0),
            ordering_bonus: ordering_bonus + killer_bonus,
            lp_quiet,
        });
    }
}
