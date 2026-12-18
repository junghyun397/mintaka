use crate::eval::pattern_ordering;
use crate::game_state::GameState;
use crate::memo::transposition_table;
use crate::memo::tt_entry::{TTEntry, TTEntryBucketProbe};
use crate::movegen::move_generator;
use crate::movegen::move_list::MainMoveEntry;
use crate::movegen::move_picker::{MovePicker, ThreatComplexKind};
use crate::params;
use crate::principal_variation::PrincipalVariation;
use crate::protocol::response::Response;
use crate::search_endgame::{ThreatSearchKind, find_immediate_win, min_endgame_stones, quiescence_search};
use crate::thread_data::{RootMove, ThreadData};
use crate::thread_type::ThreadType;
use crate::utils::depth;
use crate::utils::depth::Depth;
use crate::utils::score_kind::ScoreKind;
use rusty_renju::bitfield::Bitfield;
use rusty_renju::const_for;
use rusty_renju::notation::pos::{self, MaybePos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::notation::score::{MaybeScore, Score};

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

    let mut pv = PrincipalVariation::EMPTY;
    let mut result = SearchResult {
        score: Score::DRAW,
        pv: PrincipalVariation::EMPTY,
        depth: Depth::ZERO,
        selective_depth: Depth::ZERO,
    };

    let mut mate_count = 0;
    let mut best_move_changes = 0;

    td.clear_root_moves();

    let starting_depth = Depth::from_i32(td.tid as i32 % 10 + 1);
    'iterative_deepening: for depth in starting_depth.value_i32() ..= td.config.max_depth().value_i32() {
        let depth = Depth::from_i32(depth);

        let iter_score = if depth < Depth::from_i32(5) {
            let score = pvs::<R, TH, RootNode>(td, &mut pv, &mut state, depth, Score::NEG_INF, Score::INF, false);
            td.sort_root_moves();

            score
        } else {
            aspiration::<R, TH>(&mut pv, td, &mut state, depth, result.score)
        };

        if td.is_aborted() {
            result = partial_root_result(&td.root_moves, depth, result);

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
                        && (!completed.score.is_win() || root_move.score >= completed.score))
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

    if TH::IS_MAIN
        && td.should_check_limit()
        && td.search_limit_exceeded()
    {
        td.set_aborted();
        return Score::DRAW;
    }

    if td.is_aborted() {
        return Score::DRAW;
    }

    if state.board.stones as usize == pos::BOARD_SIZE
        || td.config.draw_condition.is_some_and(|draw_in| state.len() as u32 >= draw_in)
    {
        return Score::DRAW;
    }

    if td.ply >= depth::MAX_PLY {
        return td.evaluator.evaluate(&state.board);
    }

    td.batch_counter.increment();
    td.selective_depth = td.selective_depth.max(Depth::from_i32(td.ply as i32));

    let mut child_pv = PrincipalVariation::EMPTY;

    {
        let (score, pos) = find_immediate_win(&td.config, state, td.ply);

        if NT::IS_ROOT && td.root_moves.is_empty()
            && let Some(pos) = pos.ok()
        {
            td.ensure_root_move(pos);
        }

        if score.is_some() { // immediate win or lose
            if NT::IS_ROOT {
                td.singular_root = true;

                if let Some(root_move) = td.root_moves.first_mut() {
                    root_move.update(
                        score.unwrap(), &child_pv, depth_left, td.selective_depth, alpha, beta,
                    );
                }
            }

            if NT::IS_PV && let Some(pos) = pos.ok() {
                pv.set(pos);
            }

            return score.unwrap();
        }

        if let Some(pos) = pos.ok() { // defend immediate win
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

    if depth_left <= Depth::ZERO {
        return if state.board.stones >= min_endgame_stones::<{ ThreatSearchKind::VCF }>() {
            quiescence_search::<R, { ThreatSearchKind::VCF }>(
                td, pv, depth_left.min(Depth::ZERO), state, alpha, beta, NT::IS_PV,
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

    let patterns = &state.board.patterns;
    let fork_fours = patterns.effective_fork_four_field(!state.board.player);
    let three_fours = patterns.effective_fork_three_four_field(!state.board.player);

    let threat_kind = if !fork_fours.is_empty() {
        Some(ThreatComplexKind::ForkFour(fork_fours | patterns.indexes[!state.board.player].fours()))
    } else if !three_fours.is_empty() {
        move_generator::three_four_responses(&state.board, three_fours)
            .map(ThreatComplexKind::ForkThreeFour)
    } else {
        None
    };

    let mut static_eval: MaybeScore;
    let tt_move: MaybePos;
    let tt_pv: bool;

    let tt_entry = td.tt.probe(state.board.hash_key);

    if let Some(TTEntryBucketProbe { entry, .. }) = tt_entry {
        let entry_tt_score = MaybeScore::from_i32(entry.score as i32);
        static_eval = MaybeScore::from_i32(entry.eval as i32);
        tt_move = entry.best_move;
        tt_pv = entry.tt_flag.is_pv();

        // tt-cutoff
        if !NT::IS_PV
            && entry_tt_score.is_some()
            && (
                depth_left.value_i32() <= entry.depth as i32 
                    || entry.quiescence_depth == TTEntry::QUIESCENCE_PROVEN_DEPTH
            )
            && let entry_tt_score = transposition_table::decode_mate_distance(entry_tt_score.unwrap(), td.ply)
            && match entry.tt_flag.maybe_score_kind() {
                Some(ScoreKind::LowerBound) => entry_tt_score >= beta,
                Some(ScoreKind::UpperBound) => entry_tt_score <= alpha,
                Some(ScoreKind::Exact) => true,
                None => false,
            } 
        {
            if entry_tt_score >= beta
                && let Some(pos) = tt_move.ok()
                && threat_kind.is_none()
                && state.board.is_legal_move(pos)
                && !state.board.patterns.field[state.board.player][pos.idx_usize()].is_tactical()
            {
                td.push_killer(pos);
                td.ht.reward(state, pos, depth_left);
            }

            return entry_tt_score;
        }
    } else {
        static_eval = MaybeScore::NONE;
        tt_move = MaybePos::NONE;
        tt_pv = NT::IS_PV;
    }

    if !NT::IS_ROOT
        && threat_kind.is_none()
        && tt_move.is_none()
        && depth_left >= Depth::from_i32(5)
    {
        depth_left -= Depth::from_i32(1);
    }

    let defer_eval = cfg!(feature = "neural-eval")
        && threat_kind.is_some() && depth_left == Depth::from_i32(1);

    if static_eval.is_none() && !defer_eval {
        static_eval = td.evaluator.evaluate(&state.board).into();
    }

    td.ss[td.ply].static_eval = static_eval;

    let pruning_eval = static_eval.ok().filter(|_| !NT::IS_PV && threat_kind.is_none());

    let is_improving = td.ply > 1
        && pruning_eval.zip(td.ss[td.ply - 2].static_eval.ok())
            .is_some_and(|(eval, prev)| eval > prev);

    if let Some(static_eval) = pruning_eval {
        // razoring
        if !alpha.is_mate() && !beta.is_mate()
            && depth_left <= params::RAZORING_MAX_DEPTH_LEFT
            && static_eval + params::RAZORING_MARGIN[depth_left.value_usize()] < alpha
        {
            let score = quiescence_search::<R, { ThreatSearchKind::VCF }>(
                td, &mut child_pv, Depth::ZERO, state, alpha, alpha + 1, false,
            );

            if td.is_aborted() {
                return Score::DRAW;
            }

            if score <= alpha {
                return score;
            }
        }

        // reverse futility pruning
        if !beta.is_mate() && depth_left <= params::RFP_MAX_DEPTH {
            let mut margin = params::RFP_BASE + params::RFP_MUL * depth_left.value_i32()
                - params::RFP_IMPROVING * i32::from(is_improving);

            if cut_node && !tt_pv {
                margin = margin.min(params::RFP_CUT_MARGIN);
            }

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
    let mut node_expanded = false;
    let mut leading_move_score = i16::MIN;

    let mut searched = Bitfield::ZERO_FILLED;

    let tt_move = if NT::IS_ROOT {
        td.root_moves.first().map_or(tt_move, |root_move| root_move.pos.into())
    } else {
        tt_move
    };

    let mut move_picker = MovePicker::init_new(tt_move, td.killers[td.ply], threat_kind);
    move_picker.set_policy(NT::IS_PV || depth_left >= Depth::from_i32(4));

    'position_search: while let Some(MainMoveEntry { pos, score: move_score, history_score, .. }) = move_picker.next(td, state) {
        if !state.board.is_legal_move(pos) {
            continue;
        }

        if NT::IS_ROOT {
            td.ensure_root_move(pos);
        }

        move_number += 1;

        let pruning_score = if history_score.is_some() {
            Some(move_score)
        } else if move_picker.uses_policy() {
            None
        } else {
            Some(pattern_ordering::score(&state.board, pos))
        };

        let pruning_gap = if let Some(score) = pruning_score {
            leading_move_score = leading_move_score.max(score);
            i32::from(leading_move_score) - i32::from(score)
        } else {
            0
        };

        let player_pattern = state.board.patterns.field[state.board.player][pos.idx_usize()];
        let opponent_pattern = state.board.patterns.field[!state.board.player][pos.idx_usize()];

        let on_three = player_pattern.has_open_three();
        let on_four = player_pattern.has_any_four();
        let on_opponent_three = opponent_pattern.has_open_three();

        let is_tactical = on_three | on_four | on_opponent_three;

        // late move reduction
        let reduction = if node_expanded
            && depth_left > Depth::from_i32(2)
            && (!NT::IS_ROOT || move_number > 2)
            && move_score < move_generator::KILLER_MOVE_SCORE
            && threat_kind.is_none()
        {
            let base = td.lookup_lmr_table(depth_left, move_number).value_i32();

            let node_adjustment = i32::from(cut_node) - i32::from(NT::IS_PV);

            let history_adjustment = match history_score {
                Some(score) if score > 0 => -1,
                Some(score) if score < -4096 => 1,
                _ => 0,
            };

            let tactical_extension = i32::from(is_tactical && td.ply < 3);

            (base + node_adjustment + history_adjustment - tactical_extension).max(0)
        } else {
            0
        };

        // late move pruning
        if let Some(eval) = pruning_eval
            && (!node_expanded || !best_score.is_lose())
            && !is_tactical
        {
            // move count pruning
            let lmp_margin = lookup_lmp_mc_table(depth_left, is_improving);
            if move_number >= lmp_margin && pruning_gap > 192 {
                move_picker.skip_lp_quiets();
                continue 'position_search;
            }

            // futility pruning
            if !alpha.is_win() {
                let depth = depth_left.value_i32();
                if eval + futility_margin(depth) <= alpha {
                    move_picker.skip_lp_quiets();
                    continue 'position_search;
                }

                let reduced_depth = (depth - reduction).max(2);
                if reduction > 0 && eval + futility_margin(reduced_depth) <= alpha {
                    continue 'position_search;
                }
            }
        }

        td.tt.prefetch(state.board.hash_key.set(state.board.player, pos));

        td.play(state, pos);

        if threat_kind.is_none() {
            searched.set(pos);
        }

        let extend_three = on_three && threat_kind.is_none()
            && !state.board.patterns.indexes[state.board.player].has_any_four()
            && !state.board.patterns.effective_fork_four_field(!state.board.player).is_empty();

        let new_full_depth = depth_left - 1 + extend_three as i32;
        let new_depth = if reduction > 0 {
            (new_full_depth - reduction).max(Depth::from_i32(1))
        } else {
            new_full_depth
        };

        let nodes_before = td.batch_counter.count_local_exact();

        let score = if !node_expanded { // full-window search
            node_expanded = true;

            -pvs::<R, TH, NT::NextType>(td, &mut child_pv, state, new_depth, -beta, -alpha, !NT::IS_PV && !cut_node)
        } else { // zero-window search
            let mut score = -pvs::<R, TH, OffPVNode>(
                td, &mut child_pv, state, new_depth, -alpha - 1, -alpha, true,
            );

            if score > alpha
                && new_depth < new_full_depth
            { // zero-window failed, full-depth null-window search
                score = -pvs::<R, TH, OffPVNode>(
                    td, &mut child_pv, state, new_full_depth, -alpha - 1, -alpha, !cut_node,
                );
            }

            if NT::IS_PV
                && alpha < score && score < beta
            { // exact value required, full-window search
                score = -pvs::<R, TH, NT::NextType>(
                    td, &mut child_pv, state, new_full_depth, -beta, -alpha, false,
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

    if !node_expanded {
        best_score = static_eval.unwrap_or_else(|| td.evaluator.evaluate(&state.board));
        static_eval = best_score.into();
    }

    if NT::IS_ROOT && move_number == 1 {
        td.singular_root = true;
    }

    let score_kind = ScoreKind::from_alpha_beta(best_score, original_alpha, beta);

    if alpha > original_alpha {
        let best_move = best_move.unwrap();

        if threat_kind.is_none() {
            if !state.board.patterns.field[state.board.player][best_move.idx_usize()].is_tactical() {
                td.push_killer(best_move);
            }

            td.ht.update(state, searched, best_move, depth_left);
        }
    }

    td.tt.store(
        state.board.hash_key,
        best_move,
        depth_left,
        0,
        Some(score_kind),
        static_eval,
        transposition_table::encode_mate_distance(best_score, td.ply).into(),
        tt_pv | NT::IS_PV,
    );

    best_score
}

fn futility_margin(depth: i32) -> i32 {
    params::FP_BASE + params::FP_MUL * depth * depth
}

fn lookup_lmp_mc_table(depth: Depth, is_improving: bool) -> usize {
    let clamped_depth = (depth.value_i32() - 1).min(11) as usize;

    LMP_MC_TABLE[is_improving as usize][clamped_depth]
}

const LMP_MC_TABLE: [[usize; 12]; 2] = build_lmp_mc_table();

const fn build_lmp_mc_table() -> [[usize; 12]; 2] {
    let mut lmp_table = [[0; 12]; 2];

    const_for!(depth in 0, 12; {
        let pow_depth = depth as f64 * depth as f64;

        lmp_table[0][depth] = params::LMP_BASE + (pow_depth / params::LMP_DIV_NON_IMPROVING) as usize;
        lmp_table[1][depth] = params::LMP_BASE + (pow_depth / params::LMP_DIV_IMPROVING) as usize;
    });

    lmp_table
}
