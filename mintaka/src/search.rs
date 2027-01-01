use crate::memo::transposition_table;
use crate::memo::tt_entry::TTDepth;
use crate::movegen::move_generator;
use crate::movegen::move_picker::MovePicker;
use crate::{params, search_statics};
use crate::principal_variation::PrincipalVariation;
use crate::protocol::response::Response;
use crate::search_endgame::{EndgameSearchKind, min_endgame_stones, quiescence_search};
use crate::thread_data::{RootMove, ThreadData};
use crate::thread_type::ThreadType;
use crate::utils::depth;
use crate::utils::depth::Depth;
use crate::utils::score_kind::ScoreKind;
use rusty_renju::bitfield::Bitfield;
use rusty_renju::game_state::GameState;
use rusty_renju::notation::pos::{self, MaybePos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::notation::score::{MaybeScore, Score};
use rusty_renju::utils::empty::Empty;
use crate::movegen::move_list::MainMoveEntry;

const RAZORING_MAX_DEPTH: Depth = Depth::from_i32(2);
const MIN_REDUCTION_DEPTH: Depth = Depth::from_i32(2);
const EARLY_CUT_MOVECOUNT: usize = 3;
const EARLY_CUT_MIN_DEPTH: Depth = Depth::from_value(3 * Depth::SCALE / 2);

trait NodeType {
    const IS_ROOT: bool;
    const IS_PV: bool;

    type NextType: NodeType;
}

struct RootNode; impl NodeType for RootNode {
    const IS_ROOT: bool = true;
    const IS_PV: bool = true;
    type NextType = PVNode;
}

struct PVNode; impl NodeType for PVNode {
    const IS_ROOT: bool = false;
    const IS_PV: bool = true;
    type NextType = Self;
}

struct OffPVNode; impl NodeType for OffPVNode {
    const IS_ROOT: bool = false;
    const IS_PV: bool = false;
    type NextType = Self;
}

#[derive(Copy, Clone)]
pub struct SearchResult {
    pub score: Score,
    pub pv: PrincipalVariation,
    pub depth: Depth,
    pub selective_depth: Depth,
}

impl SearchResult {
    pub fn best_move(&self) -> MaybePos {
        self.pv.first()
    }
}

pub fn iterative_deepening<const R: RuleKind, TH: ThreadType>(
    td: &mut ThreadData<R, TH>,
    mut state: GameState<R>,
) -> SearchResult {
    let position_hash = state.board.hash_key;

    let mut pv = PrincipalVariation::empty();
    let mut result = SearchResult {
        score: Score::DRAW,
        pv: PrincipalVariation::empty(),
        depth: Depth::ZERO,
        selective_depth: Depth::ZERO,
    };

    let mut mate_count = 0;
    let mut best_move_changes = 0;

    td.clear_root_moves();

    let starting_depth = Depth::from_i32(td.tid as i32 % 10 + 1);
    'iterative_deepening: for depth in starting_depth.to_i32() ..= td.config.max_depth().to_i32() {
        let depth = Depth::from_i32(depth);

        let iter_score = if depth < params::ASPIRATION_MIN_DEPTH {
            let score = pvs::<R, TH, RootNode>(td, &mut pv, &mut state, depth, Score::NEG_INF, Score::INF, false);
            td.sort_root_moves();

            score
        } else {
            aspiration::<R, TH>(&mut pv, td, &mut state, depth, result.score)
        };

        if td.is_aborted() {
            result = partial_root_result(&td.root_moves, depth, result);

            if TH::IS_MAIN && result.best_move().is_none()
                && let Some(first) = td.root_moves.first()
            {
                result.pv.set(first.pos);
            }

            break 'iterative_deepening;
        }

        if result.best_move().is_some() && result.best_move() != pv.first() {
            best_move_changes += 1;
        }

        result = SearchResult {
            score: iter_score,
            pv,
            depth,
            selective_depth: td.selective_depth,
        };

        if TH::IS_MAIN {
            td.thread_type.make_response(Response::Status {
                hash: position_hash,
                best_move: result.best_move(),
                score: result.score,
                pv: result.pv,
                total_nodes: td.batch_counter.count_global(),
                time_elapsed: td.thread_type.time_manager().elapsed(),
                depth,
                selective_depth: result.selective_depth,
            })
        }

        if iter_score.is_mate() {
            mate_count += 1;

            if depth - starting_depth > Depth::from_i32(10)
                && mate_count > 4
            {
                break 'iterative_deepening;
            }
        } else {
            mate_count = 0;
        }

        if TH::IS_MAIN {
            let best_move_search_share = result.best_move().ok()
                .and_then(|pos| td.root_moves.get(td.root_indexes[pos.idx_usize()] as usize))
                .map(|root_move|
                    root_move.nodes as f64 / td.batch_counter.count_local_exact() as f64
                )
                .unwrap_or(1.0);

            td.thread_type.time_manager_mut().update_each_depth(
                td.singular_root,
                best_move_changes,
                best_move_search_share,
            )
        }

        if TH::IS_MAIN
            && td.thread_type.time_manager().is_soft_limit_reached(&td.batch_counter)
        {
            break 'iterative_deepening;
        }

        best_move_changes = 0;

        td.singular_root = false;
    }

    if TH::IS_MAIN {
        td.set_aborted();
    }

    result
}

fn partial_root_result(root_moves: &[RootMove], depth: Depth, completed: SearchResult) -> SearchResult {
    root_moves.iter()
        .find(|root_move|
            root_move.depth == depth
                && (completed.best_move().is_none()
                    || root_move.score_kind != ScoreKind::UpperBound
                        && !root_move.score.is_lose()
                        && (!completed.score.is_win() || root_move.score >= completed.score)
                )
        )
        .map(Into::into)
        .unwrap_or(completed)
}

fn aspiration<const R: RuleKind, TH: ThreadType>(
    pv: &mut PrincipalVariation,
    td: &mut ThreadData<R, TH>,
    state: &mut GameState<R>,
    max_depth: Depth,
    prev_score: Score,
) -> Score {
    let mut delta = params::ASPIRATION_DELTA_BASE + prev_score.value_i32().pow(2) / params::ASPIRATION_DELTA_DIV;
    let mut alpha = prev_score - delta;
    let mut beta = prev_score + delta;

    loop {
        let score = pvs::<R, TH, RootNode>(td, pv, state, max_depth, alpha, beta, false);
        td.sort_root_moves();

        if td.is_aborted() {
            return Score::DRAW;
        }

        if score <= alpha { // fail-low
            beta = (alpha + beta) / 2;
            alpha = score - delta;

            if TH::IS_MAIN {
                td.thread_type.time_manager_mut().update_fail_low();
            }
        } else if score >= beta { // fail-high
            beta = score + delta;
        } else { // exact
            return score;
        }

        delta *= 2;
    }
}

fn pvs<const R: RuleKind, TH: ThreadType, NT: NodeType>(
    td: &mut ThreadData<R, TH>,
    pv: &mut PrincipalVariation,
    state: &mut GameState<R>,
    mut depth_left: Depth,
    mut alpha: Score,
    mut beta: Score,
    cut_node: bool,
) -> Score {
    pv.clear();

    let searching_root_move = NT::IS_ROOT && TH::IS_MAIN && td.root_moves.is_empty();

    td.check_search_limit_conditional();

    if td.is_aborted() && !searching_root_move {
        return Score::DRAW;
    }

    if state.board.stones as usize == pos::BOARD_SIZE
        || td.config.draw_in.is_some_and(|draw_in| state.len() as u32 >= draw_in)
    {
        return Score::DRAW;
    }

    if td.ply >= depth::MAX_PLY || state.history.is_full() {
        return td.evaluator.evaluate(&state.board);
    }

    td.batch_counter.increment();
    td.selective_depth = td.selective_depth.max(Depth::from_i32(td.ply as i32));

    let excluded_move = td.ss[td.ply].excluded_move;
    let mut child_pv = PrincipalVariation::empty();

    let mut threat_responses = None;

    {
        let (mut score, pos) = search_statics::find_immediate_win(&td.config, state, td.ply);

        if score.is_none() && pos.is_none() && depth_left > Depth::ZERO {
            let fork_fours = state.board.patterns.effective_fork_four_field(!state.board.player).ok();

            let responses = if let Some(fork_fours) = fork_fours {
                move_generator::generate_fork_four_responses(&state.board, fork_fours)
            } else if state.board.is_player_renju_black()
                && let Some(forbidden_forks) = search_statics::find_forbidden_forks(&state.board).ok()
            {
                move_generator::generate_forbidden_fork_responses(&state.board, forbidden_forks)
            } else if let Some(three_fours) = state.board.patterns.effective_fork_three_four_field(!state.board.player).ok() {
                move_generator::generate_three_four_responses(&state.board, three_fours)
            } else {
                None
            };

            if let Some(mut responses) = responses {
                if let Some(excluded) = excluded_move.ok() {
                    responses.exclude(excluded);
                }

                threat_responses = responses.ok();

                if fork_fours.is_some() && threat_responses.is_none() {
                    score = if td.config.draw_in.is_some_and(|limit| state.len() + 4 > limit as usize) {
                        Score::DRAW
                    } else {
                        Score::lose_in(td.ply + 4)
                    }.into();
                }
            }
        }

        if NT::IS_ROOT && td.root_moves.is_empty()
            && let Some(pos) = pos.ok()
        {
            td.ensure_root_move(pos);

            if searching_root_move {
                td.check_search_limit();

                if td.is_aborted() {
                    return Score::DRAW;
                }
            }
        }

        // immediate win or lose
        if let Some(score) = score.ok() {
            if NT::IS_ROOT {
                td.singular_root = true;

                if let Some(root_move) = td.root_moves.first_mut() {
                    root_move.update(
                        score, &child_pv, depth_left, td.selective_depth, alpha, beta,
                    );
                }
            }

            if NT::IS_PV && let Some(pos) = pos.ok() {
                pv.set(pos);
            }

            return score;
        }

        // defend immediate win
        if let Some(pos) = pos.ok() {
            if NT::IS_ROOT {
                td.singular_root = true;
            }

            td.ss[td.ply].static_eval = MaybeScore::NONE;
            td.ss[td.ply].on_pv = NT::IS_PV;

            td.play(state, pos);

            let nodes_before = td.batch_counter.count_local_exact();

            // no depth reduction for forced response
            let score = -pvs::<R, TH, NT::NextType>(
                td, &mut child_pv, state, depth_left, -beta, -alpha, !NT::IS_PV && !cut_node,
            );

            td.undo(state, pos);

            if NT::IS_ROOT {
                td.root_moves[0].nodes += td.batch_counter.count_local_exact() - nodes_before;
            }

            if td.is_aborted() {
                return Score::DRAW;
            }

            if NT::IS_ROOT {
                td.root_moves[0].update(
                    score, &child_pv, depth_left, td.selective_depth, alpha, beta,
                );
            }

            if NT::IS_PV {
                pv.update(pos, &child_pv);
            }

            return score;
        }
    }

    let on_threat = threat_responses.is_some();

    if depth_left <= Depth::ZERO {
        return if state.board.stones >= min_endgame_stones::<{ EndgameSearchKind::VCF }>() {
            quiescence_search::<R, { EndgameSearchKind::VCF }>(
                td, pv, Depth::ZERO, state, alpha, beta, NT::IS_PV,
            )
        } else {
            td.evaluator.evaluate(&state.board)
        }
    }

    if !NT::IS_ROOT {
        alpha = alpha.max(Score::lose_in(td.ply));
        beta = beta.min(Score::win_in(td.ply));
        if alpha >= beta { // mate distance pruning
            return alpha;
        }
    }

    let singular_search = excluded_move.is_some();
    let (tt_entry, tt_write) = if singular_search {
        (None, None)
    } else {
        let (entry, write) = td.tt.probe(state.board.hash_key);
        (entry, Some(write))
    };

    let mut static_eval: MaybeScore;
    let tt_move: MaybePos;
    let tt_pv: bool;

    let mut singular_beta = None;

    if singular_search {
        static_eval = td.ss[td.ply].static_eval;
        tt_move = MaybePos::NONE;
        tt_pv = false;
    } else if let Some(entry) = tt_entry {
        let tt_depth = entry.depth();
        let entry_tt_score = MaybeScore::from_i32(entry.score as i32);
        static_eval = MaybeScore::from_i32(entry.eval as i32);
        tt_move = entry.best_move;
        tt_pv = entry.is_pv();

        // tt-cutoff
        if !NT::IS_PV
            && entry_tt_score.is_some()
            && match tt_depth {
                TTDepth::Pvs(depth) => depth >= depth_left,
                TTDepth::Eval | TTDepth::Quiescence(_) => false,
                TTDepth::Proven => true,
            }
            && let entry_tt_score = transposition_table::decode_mate_distance(entry_tt_score.unwrap(), td.ply)
            && match entry.score_kind() {
                Some(ScoreKind::LowerBound) => entry_tt_score >= beta,
                Some(ScoreKind::UpperBound) => entry_tt_score <= alpha,
                Some(ScoreKind::Exact) => true,
                None => false,
            } 
        {
            if entry_tt_score >= beta
                && let Some(pos) = tt_move.ok()
                && state.board.is_legal_move(pos)
                && !state.board.patterns.field[state.board.player][pos.idx_usize()].is_tactical()
            {
                td.push_killer(pos);
                td.ht.reward(state, pos, depth_left);
            }

            return entry_tt_score;
        }

        // precheck singular extension
        if !NT::IS_ROOT
            && depth_left >= params::SINGULAR_MIN_DEPTH
            && Depth::from_i32(td.ply as i32) < depth_left
            && let TTDepth::Pvs(depth) = tt_depth
            && depth >= depth_left - params::SINGULAR_TT_DEPTH_MARGIN
            && matches!(entry.score_kind(), Some(ScoreKind::LowerBound | ScoreKind::Exact))
            && let Some(score) = entry_tt_score.ok()
            && !score.is_mate()
        {
            let margin = (params::SINGULAR_MARGIN * depth_left).to_i32();
            singular_beta = Some((score - margin).clamp_non_mate());
        }
    } else {
        static_eval = MaybeScore::NONE;
        tt_move = MaybePos::NONE;
        tt_pv = NT::IS_PV;
    }

    // Internal iterative reduction
    if !NT::IS_ROOT
        && !singular_search
        && !on_threat
        && tt_move.is_none()
        && depth_left >= params::IIR_MIN_DEPTH
    {
        depth_left -= Depth::UNIT;
    }

    let defer_eval = cfg!(feature = "neural-eval")
        && on_threat && depth_left <= Depth::UNIT;

    if static_eval.is_none() && !defer_eval {
        static_eval = td.evaluator.evaluate(&state.board).into();

        if let Some(write) = tt_write {
            write.store(MaybePos::NONE, TTDepth::Eval, None, static_eval, MaybeScore::NONE, tt_pv);
        }
    }

    td.ss[td.ply].static_eval = static_eval;

    let pruning_eval = static_eval.ok().filter(|_| !NT::IS_PV && !on_threat && !singular_search);

    let is_improving = td.ply > 1
        && pruning_eval.zip(td.ss[td.ply - 2].static_eval.ok())
            .is_some_and(|(static_eval, prev)| static_eval > prev);

    if let Some(static_eval) = pruning_eval
        && !beta.is_mate()
    {
        // razoring
        if depth_left <= RAZORING_MAX_DEPTH && !alpha.is_mate()
            && static_eval + razoring_margin(depth_left) <= alpha
        {
            return quiescence_search::<R, { EndgameSearchKind::VCF }>(
                td, &mut child_pv, Depth::ZERO, state, alpha, beta, false,
            );
        }

        // reverse futility pruning
        if depth_left <= params::RFP_MAX_DEPTH {
            let margin = rfp_margin(depth_left, is_improving, cut_node && !tt_pv);

            if static_eval - margin >= beta {
                return (static_eval + beta) / 2;
            }
        }
    }

    td.clear_killer();

    let original_alpha = alpha;
    let mut best_score = Score::NEG_INF;
    let mut best_move = MaybePos::NONE;

    let mut move_number = 0;

    let mut searched = Bitfield::ZERO_FILLED;

    let tt_move = if NT::IS_ROOT {
        td.root_moves.first().map_or(tt_move, |root_move| root_move.pos.into())
    } else {
        tt_move
    };

    let can_reduce = depth_left > MIN_REDUCTION_DEPTH;
    let use_policy = cfg!(feature = "neural-eval") && !defer_eval;

    let mut move_picker = MovePicker::init_new(tt_move, threat_responses, use_policy);

    let width = if NT::IS_ROOT
        || singular_search
        || (on_threat && (NT::IS_PV || alpha.is_mate()))
    {
        pos::BOARD_SIZE
    } else {
        let plies = depth_left.to_i32_ceil() as usize;
        let wide = if on_threat { cut_node } else { NT::IS_PV || is_improving } as usize;

        1 + plies * (1 + wide)
    };

    let mut policy_leader = i16::MIN;

    'position_search: while (move_number < width || best_score.is_lose())
        && let Some((ordering_score, MainMoveEntry { pos, history_score, is_quiet, policy_score })) = move_picker.next(td, state)
    {
        if !state.board.is_legal_move(pos)
            || excluded_move == pos.into()
        {
            continue;
        }

        if NT::IS_ROOT {
            td.ensure_root_move(pos);

            if searching_root_move && move_number == 0 {
                td.check_search_limit();

                if td.is_aborted() {
                    return Score::DRAW;
                }
            }
        }

        move_number += 1;

        if ordering_score != move_generator::TT_MOVE_SCORE {
            policy_leader = policy_leader.max(policy_score);
        }

        // late move reduction
        let reduction = if can_reduce && move_number > 1 + NT::IS_ROOT as usize
            && (!on_threat || !best_score.is_lose())
        {
            let mut reduction = params::LMR_BASE + td.lmr_table.lookup(depth_left, move_number);

            let node = cut_node as i32 - NT::IS_PV as i32;
            let history = (history_score < params::LMR_BAD_HISTORY) as i32 - (history_score > 0) as i32;

            reduction += params::LMR_STEP * (node + history);
            reduction = reduction.max(Depth::ZERO);

            // policy gap reduction
            if use_policy
                && !NT::IS_ROOT
                && !singular_search
                && !best_score.is_lose() && !alpha.is_mate()
            {
                let gap = policy_leader - policy_score - params::ORDERING_UNIT as i16;
                let extra = (i32::from(gap) * Depth::SCALE / 64).clamp(0, 3 * Depth::SCALE);

                reduction += Depth::from_value(extra);
            }

            reduction
        } else {
            Depth::ZERO
        };

        // futility pruning
        if let Some(static_eval) = pruning_eval
            && is_quiet && !best_score.is_lose() && !alpha.is_win()
        {
            if static_eval + futility_margin(depth_left) <= alpha {
                move_picker.skip_quiets();
                continue 'position_search;
            }

            if reduction > Depth::ZERO
                && static_eval + futility_margin(reduced_depth(depth_left, reduction)) <= alpha
            {
                continue 'position_search;
            }
        }

        // singular extension
        let singular = if let Some(threshold) = singular_beta
            && tt_move == pos.into()
        {
            let probe_depth = depth_left * params::SINGULAR_PROBE_FACTOR;

            td.ss[td.ply].excluded_move = tt_move;
            let alternative = pvs::<R, TH, OffPVNode>(
                td, &mut child_pv, state, probe_depth, threshold - 1, threshold, cut_node,
            );
            td.ss[td.ply].excluded_move = MaybePos::NONE;

            if td.is_aborted() {
                return Score::DRAW;
            }

            alternative < threshold
        } else {
            false
        };

        td.tt.prefetch(state.board.hash_key.set(state.board.player, pos));

        let on_three = state.board.patterns.field[state.board.player][pos.idx_usize()].has_open_three();
        td.play(state, pos);

        searched.set(pos);

        // extension
        let extension = if singular {
            params::SINGULAR_EXTENSION
        } else if on_three && !on_threat // extend three
            && !state.board.patterns.indexes[state.board.player].has_any_four()
            && !state.board.patterns.effective_fork_four_field(!state.board.player).is_empty()
        {
            params::THREE_EXTENSION
        } else {
            Depth::ZERO
        };

        let full_depth = depth_left + extension;
        let child_depth = full_depth - Depth::UNIT;

        let nodes_before = td.batch_counter.count_local_exact();

        let score = if move_number == 1 { // full-window search
            -pvs::<R, TH, NT::NextType>(
                td, &mut child_pv, state, child_depth, -beta, -alpha, !NT::IS_PV && !cut_node,
            )
        } else { // zero-window search
            let mut probe_depth = reduced_depth(full_depth, reduction) - Depth::UNIT;
            if cut_node && pruning_eval.is_some() && move_number <= EARLY_CUT_MOVECOUNT
                && state.board.patterns.five_pos[!state.board.player][0].is_none()
            {
                probe_depth = probe_depth.max(EARLY_CUT_MIN_DEPTH.min(child_depth));
            }

            let mut score = -pvs::<R, TH, OffPVNode>(
                td, &mut child_pv, state, probe_depth, -alpha - 1, -alpha, true,
            );

            if score > alpha && probe_depth < child_depth {
                score = -pvs::<R, TH, OffPVNode>(
                    td, &mut child_pv, state, child_depth, -alpha - 1, -alpha, !cut_node,
                );
            }

            if NT::IS_PV && alpha < score && score < beta {
                score = -pvs::<R, TH, NT::NextType>(
                    td, &mut child_pv, state, child_depth, -beta, -alpha, false,
                );
            }

            score
        };

        if NT::IS_ROOT {
            td.root_moves[td.root_indexes[pos.idx_usize()] as usize].nodes
                += td.batch_counter.count_local_exact() - nodes_before;
        }

        td.undo(state, pos);

        if td.is_aborted() {
            return Score::DRAW;
        }

        if NT::IS_ROOT {
            td.root_moves[td.root_indexes[pos.idx_usize()] as usize].update(
                score, &child_pv, depth_left, td.selective_depth, alpha, beta,
            );
        }

        if score <= best_score {
            continue;
        }

        best_score = score;

        if score > alpha {
            best_move = pos.into();
            alpha = score;

            if NT::IS_PV {
                pv.update(pos, &child_pv);
            }

            if alpha >= beta {
                break 'position_search;
            }
        }
    }

    let Some(tt_write) = tt_write else {
        return best_score;
    };

    if move_number == 0 {
        best_score = static_eval.unwrap_or_else(|| td.evaluator.evaluate(&state.board));
        static_eval = best_score.into();
    }

    if NT::IS_ROOT && move_number == 1 {
        td.singular_root = true;
    }

    let score_kind = ScoreKind::from_alpha_beta(best_score, original_alpha, beta);

    if alpha > original_alpha {
        let best_move = best_move.unwrap();

        if !state.board.patterns.field[state.board.player][best_move.idx_usize()].is_tactical() {
            td.push_killer(best_move);
        }

        td.ht.update(state, searched, best_move, depth_left);
    }

    tt_write.store(
        best_move,
        TTDepth::Pvs(depth_left),
        Some(score_kind),
        static_eval,
        transposition_table::encode_mate_distance(best_score, td.ply).into(),
        tt_pv | NT::IS_PV,
    );

    best_score
}

fn futility_margin(depth: Depth) -> i32 {
    params::FP_BASE + (params::FP_MUL * depth * depth).to_i32()
}

fn razoring_margin(depth: Depth) -> i32 {
    32 + (48 * depth).to_i32()
}

fn rfp_margin(depth: Depth, improving: bool, cut_node: bool) -> i32 {
    let margin = params::RFP_BASE + (params::RFP_MUL * depth).to_i32()
        - params::RFP_MUL / 2 * improving as i32;

    if cut_node {
        margin.min((params::RFP_MUL * params::RFP_CUT_DEPTH).to_i32())
    } else {
        margin
    }
}

fn reduced_depth(depth: Depth, reduction: Depth) -> Depth {
    if reduction > Depth::ZERO {
        (depth - reduction).max(MIN_REDUCTION_DEPTH)
    } else {
        depth
    }
}
