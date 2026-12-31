use crate::memo::transposition_table;
use crate::memo::tt_entry::{TTDepth, TTEntryBucketProbe};
use crate::movegen::move_generator;
use crate::movegen::move_list::EndgameMoveList;
use crate::principal_variation::PrincipalVariation;
use crate::search_statics;
use crate::thread_data::ThreadData;
use crate::thread_type::ThreadType;
use crate::utils::depth;
use crate::utils::depth::Depth;
use crate::utils::score_kind::ScoreKind;
use rusty_renju::bitfield::Bitfield;
use rusty_renju::game_state::GameState;
use rusty_renju::notation::color::Color;
use rusty_renju::notation::pos;
use rusty_renju::notation::pos::{MaybePos, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::notation::score::{MaybeScore, Score};
use rusty_renju::pattern::{self, Pattern};
use rusty_renju::utils::empty::Empty;
#[cfg(feature = "typeshare")]
use typeshare::typeshare;

#[cfg_attr(feature = "typeshare", typeshare(serialized_as = "String"))]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(std::marker::ConstParamTy, PartialEq, Eq)]
pub enum EndgameSearchKind {
    VCF, VCT, Forced,
}

pub const fn min_endgame_stones<const T: EndgameSearchKind>() -> u8 {
    match T {
        EndgameSearchKind::VCF => 9,
        EndgameSearchKind::VCT => 6,
        EndgameSearchKind::Forced => 6,
    }
}

const STRONG_VCF_COMPLEX: u8 = pattern::OPEN_THREE | pattern::POTENTIAL_FOUR;
const VCF_COMPLEX: u8 = STRONG_VCF_COMPLEX | pattern::POTENTIAL_THREE;

struct EndgameContext {
    stand_pat_ply: usize,
    min_depth: Depth,
    beta: Score,
    is_pv: bool,
}

trait EndgameProof {
    const COMPLETE_PROOF: bool;

    fn entry(four_pos: Pos, ply: usize) -> Self;

    fn stand_pat(eval: Score) -> Self;

    fn abort() -> Self;

    fn score(&self) -> Score;

    fn push_pair(&mut self, response: Pos, attack: Pos);
}

impl EndgameProof for Score {
    const COMPLETE_PROOF: bool = false;

    fn entry(_four_pos: Pos, ply: usize) -> Self {
        Score::win_in(ply)
    }

    fn stand_pat(eval: Score) -> Self {
        eval
    }

    fn abort() -> Self {
        Score::DRAW
    }

    fn score(&self) -> Score {
        *self
    }

    fn push_pair(&mut self, _response: Pos, _attack: Pos) { }
}

struct SequenceProof {
    score: Score,
    sequence: Vec<Pos>,
}

impl EndgameProof for SequenceProof {
    const COMPLETE_PROOF: bool = true;

    fn entry(four_pos: Pos, ply: usize) -> Self {
        Self { score: Score::win_in(ply), sequence: vec![four_pos] }
    }

    fn stand_pat(eval: Score) -> Self {
        Self { score: eval, sequence: vec![] }
    }

    fn abort() -> Self {
        Self::stand_pat(Score::DRAW)
    }

    fn score(&self) -> Score {
        self.score
    }

    fn push_pair(&mut self, response: Pos, attack: Pos) {
        self.sequence.push(response);
        self.sequence.push(attack);
    }
}

pub fn quiescence_search<const R: RuleKind, const T: EndgameSearchKind>(
    td: &mut ThreadData<R, impl ThreadType>,
    pv: &mut PrincipalVariation,
    depth_left: Depth,
    state: &mut GameState<R>,
    alpha: Score, beta: Score,
    is_pv: bool,
) -> Score {
    let context = EndgameContext {
        stand_pat_ply: td.ply,
        min_depth: Depth::ZERO - td.config.max_quiescence_depth.unwrap_or(Depth::PLY_LIMIT)
            .min(Depth::PLY_LIMIT - Depth::from_i32(td.ply as i32)),
        beta, is_pv,
    };

    let previous_pos = state.history.last_action_pair()[0];

    match T {
        EndgameSearchKind::VCF => {
            match state.board.player {
                Color::Black => try_vcf::<R, { Color::Black }, _, Score>(
                    td, &context, pv, state, previous_pos, Pattern::default(), depth_left, 0, alpha,
                ),
                Color::White => try_vcf::<R, { Color::White }, _, Score>(
                    td, &context, pv, state, previous_pos, Pattern::default(), depth_left, 0, alpha,
                ),
            }
        },
        EndgameSearchKind::VCT => todo!(),
        EndgameSearchKind::Forced => todo!()
    }
}

pub fn endgame_proof<const R: RuleKind, const T: EndgameSearchKind>(
    td: &mut ThreadData<R, impl ThreadType>,
    state: &mut GameState<R>,
) -> Option<Vec<Pos>> {
    let context = EndgameContext {
        stand_pat_ply: td.ply,
        min_depth: Depth::ZERO - td.config.max_quiescence_depth.unwrap_or(Depth::PLY_LIMIT)
            .min(Depth::PLY_LIMIT - Depth::from_i32(td.ply as i32)),
        beta: Score::INF, is_pv: true,
    };

    let mut pv = PrincipalVariation::empty();
    let proof = match T {
        EndgameSearchKind::VCF => {
            match state.board.player {
                Color::Black => try_vcf::<R, { Color::Black }, _, SequenceProof>(
                    td, &context, &mut pv, state, MaybePos::NONE, Pattern::default(), Depth::ZERO, 0, Score::NEG_INF,
                ),
                Color::White => try_vcf::<R, { Color::White }, _, SequenceProof>(
                    td, &context, &mut pv, state, MaybePos::NONE, Pattern::default(), Depth::ZERO, 0, Score::NEG_INF,
                ),
            }
        },
        EndgameSearchKind::VCT => todo!(),
        EndgameSearchKind::Forced => todo!(),
    };

    if td.is_aborted() || !proof.score.is_win() || proof.sequence.is_empty() {
        None
    } else {
        let mut sequence = proof.sequence;
        sequence.reverse();
        Some(sequence)
    }
}

#[allow(clippy::too_many_arguments)]
fn try_vcf<const R: RuleKind, const C: Color, TH: ThreadType, Pf: EndgameProof>(
    td: &mut ThreadData<R, TH>,
    context: &EndgameContext,
    pv: &mut PrincipalVariation,
    state: &mut GameState<R>,
    previous_pos: MaybePos,
    previous_pattern: Pattern,
    depth_left: Depth,
    vcf_ply: usize,
    mut alpha: Score,
) -> Pf {
    let ply = context.stand_pat_ply + vcf_ply;
    pv.clear();

    td.check_search_limit_conditional();

    if td.is_aborted() {
        return Pf::abort();
    }

    if vcf_ply != 0 {
        td.batch_counter.increment();
    }

    td.selective_depth = td.selective_depth.max(Depth::from_i32(ply as i32));

    if state.board.stones as usize == pos::BOARD_SIZE
        || td.config.draw_in.is_some_and(|draw_in| state.len() as u32 >= draw_in)
    {
        return Pf::stand_pat(Score::DRAW);
    }

    let forced_move = 'immediate_win: {
        if vcf_ply == 0 && !Pf::COMPLETE_PROOF {
            break 'immediate_win MaybePos::NONE;
        }

        let (immediate_score, forced_move) = search_statics::find_immediate_win(&td.config, state, ply);

        if let Some(score) = immediate_score.ok() {
            if score == Score::DRAW {
                return Pf::stand_pat(Score::DRAW);
            }

            let mate_ply = (Score::MATE.value_i32() - score.value_i32().abs()) as usize;

            td.tt.store(
                state.board.hash_key,
                forced_move,
                TTDepth::Proven,
                Some(if score.is_win() { ScoreKind::LowerBound } else { ScoreKind::UpperBound }),
                MaybeScore::NONE,
                transposition_table::encode_mate_distance(score, ply).into(),
                context.is_pv,
            );

            if context.is_pv && ply < depth::MAX_PLY && let Some(pos) = forced_move.ok() {
                pv.set(pos);
            }

            if score.is_win() {
                return Pf::entry(forced_move.unwrap(), mate_ply);
            }

            return Pf::stand_pat(score);
        }

        forced_move
    };

    let tt_depth = if Pf::COMPLETE_PROOF {
        depth_left - context.min_depth
    } else {
        depth_left + Depth::PLY_LIMIT
    };

    let mut quiescence_depth = tt_depth.to_i32().max(0) as u8 + 1;
    let mut beta = context.beta;

    if !Pf::COMPLETE_PROOF {
        alpha = alpha.max(Score::lose_in(ply));
        beta = beta.min(Score::win_in(ply + 1));

        if alpha >= beta {
            return Pf::stand_pat(alpha);
        }
    }

    let mut tt_move = MaybePos::NONE;
    let mut cached_eval = MaybeScore::NONE;
    let mut tt_pv = context.is_pv;
    let mut escape_vcf = false;

    if let Some(TTEntryBucketProbe { entry, .. }) = td.tt.probe(state.board.hash_key) {
        tt_move = entry.best_move;
        cached_eval = MaybeScore::from(entry.eval as i32);
        tt_pv |= entry.is_pv();

        let depth = entry.depth();
        let tt_score = MaybeScore::from(entry.score as i32);
        let score_kind = entry.score_kind();

        escape_vcf = !Pf::COMPLETE_PROOF
            && matches!(depth, TTDepth::Pvs(_))
            && entry.age() != td.tt.age
            && !entry.is_pv()
            && score_kind.is_some()
            && tt_score.ok().is_some_and(|score| !score.is_mate());

        if match depth {
            TTDepth::Pvs(_) => false,
            TTDepth::Quiescence(stored) => stored >= quiescence_depth,
            TTDepth::Proven => true,
        } {
            if Pf::COMPLETE_PROOF {
                if depth != TTDepth::Proven && score_kind.is_none() && tt_score.is_none() {
                    return Pf::abort();
                }
            } else if !context.is_pv && tt_score.is_some() {
                let score = transposition_table::decode_mate_distance(tt_score.unwrap(), ply);

                if match score_kind {
                    Some(ScoreKind::LowerBound) => score >= beta,
                    Some(ScoreKind::UpperBound) => score <= alpha,
                    Some(ScoreKind::Exact) => true,
                    None => false,
                } {
                    return Pf::stand_pat(score);
                }
            }
        }
    }

    let static_eval = if Pf::COMPLETE_PROOF {
        Score::DRAW
    } else {
        let eval = cached_eval.unwrap_or_else(|| td.evaluator.evaluate(&state.board));
        cached_eval = eval.into();
        eval
    };

    let original_alpha = alpha;
    let mut best_move = MaybePos::NONE;
    let mut best_proof = if !Pf::COMPLETE_PROOF && forced_move.is_some() {
        Pf::stand_pat(Score::NEG_INF)
    } else {
        Pf::stand_pat(static_eval)
    };
    let mut best_score = best_proof.score();

    'search: {
        if ply >= depth::MAX_PLY || state.history.is_full() {
            best_proof = Pf::stand_pat(if forced_move.is_some() { Score::DRAW } else { static_eval });
            best_score = best_proof.score();
            break 'search;
        }

        if !Pf::COMPLETE_PROOF && forced_move.is_none() {
            if best_score >= beta {
                quiescence_depth = 0;
                break 'search;
            }

            alpha = alpha.max(best_score);
        }

        if depth_left <= context.min_depth && (Pf::COMPLETE_PROOF || forced_move.is_none()) {
            break 'search;
        }

        let mut moves = EndgameMoveList::empty();

        if let Some(pos) = forced_move.ok() {
            moves.push(0, pos);
        } else if !Pf::COMPLETE_PROOF && let Some(previous) = previous_pos.ok() {
            if vcf_ply == 0 {
                move_generator::generate_full_endgame_moves::<R, { EndgameSearchKind::VCF }, false>(
                    &mut moves, state, previous,
                );
            } else if vcf_ply < 4 || previous_pattern.has::<STRONG_VCF_COMPLEX>() {
                move_generator::generate_endgame_moves::<R, { EndgameSearchKind::VCF }, { pattern::NONE }>(
                    &mut moves, state, previous,
                );
            } else {
                move_generator::generate_endgame_moves::<R, { EndgameSearchKind::VCF }, VCF_COMPLEX>(
                    &mut moves, state, previous,
                );
            }
        } else {
            move_generator::generate_full_endgame_moves::<R, { EndgameSearchKind::VCF }, true>(
                &mut moves, state, pos::CENTER,
            );
        }

        if let Some(tt_move) = tt_move.ok()
            && state.board.is_legal_move(tt_move)
            && forced_move.ok().map_or_else(
                || state.board.patterns.field[C][tt_move.idx_usize()].has_any_four(),
                |forced_move| tt_move == forced_move,
            )
        {
            moves.push(move_generator::TT_MOVE_SCORE, tt_move);
        }

        let mut child_pv = PrincipalVariation::empty();

        let mut plied_moves = Bitfield::ZERO_FILLED;

        while let Some((_, four_pos)) = moves.consume_best() {
            td.check_search_limit_conditional();

            if td.is_aborted() {
                return Pf::abort();
            }

            if !state.board.is_legal_move(four_pos) || plied_moves.is_hot(four_pos) {
                continue;
            }

            let player_pattern = state.board.patterns.field[C][four_pos.idx_usize()];

            if Pf::COMPLETE_PROOF && !player_pattern.has_any_four() {
                continue;
            }

            plied_moves.set(four_pos);

            let mut searched_response = MaybePos::NONE;

            td.play(state, four_pos);

            td.batch_counter.increment();

            if !Pf::COMPLETE_PROOF {
                td.selective_depth = td.selective_depth.max(Depth::from_i32(ply as i32 + 1));
            }

            let proof = 'candidate: {
                if state.board.stones as usize == pos::BOARD_SIZE
                    || td.config.draw_in.is_some_and(|draw_in| state.len() as u32 >= draw_in)
                {
                    break 'candidate Pf::stand_pat(Score::DRAW);
                }

                let (response_score, response_pos) = search_statics::find_immediate_win(&td.config, state, ply + 1);

                if let Some(score) = response_score.ok() {
                    let mate_ply = (Score::MATE.value_i32() - score.value_i32().abs()) as usize;

                    if score == Score::DRAW {
                        break 'candidate Pf::stand_pat(Score::DRAW);
                    }

                    td.tt.store(
                        state.board.hash_key,
                        response_pos,
                        TTDepth::Proven,
                        Some(if score.is_win() { ScoreKind::LowerBound } else { ScoreKind::UpperBound }),
                        MaybeScore::NONE,
                        transposition_table::encode_mate_distance(score, ply + 1).into(),
                        context.is_pv,
                    );

                    break 'candidate if score.is_lose() {
                        Pf::entry(four_pos, mate_ply)
                    } else {
                        Pf::stand_pat(-score)
                    };
                }

                let Some(response_pos) = response_pos.ok() else {
                    break 'candidate Pf::stand_pat(-td.evaluator.evaluate(&state.board));
                };

                if ply + 2 > depth::MAX_PLY || state.history.is_full() {
                    break 'candidate Pf::stand_pat(Score::DRAW);
                }

                td.tt.prefetch(state.board.hash_key.set(!C, response_pos));

                td.play(state, response_pos);

                let mut proof = try_vcf::<R, C, TH, Pf>(
                    td, context, &mut child_pv, state, four_pos.into(), player_pattern,
                    depth_left - Depth::from_i32(2), vcf_ply + 2, alpha,
                );

                searched_response = response_pos.into();

                let three_four_fork_proof = Pf::COMPLETE_PROOF
                    && player_pattern.has_open_three()
                    && proof.score() == Score::win_in(ply + 5)
                    && state.board.patterns.five_pos[!C][0].is_none()
                    && !state.board.patterns.effective_fork_four_field(C).is_empty();

                td.undo(state, response_pos);

                if td.is_aborted() {
                    break 'candidate Pf::abort();
                }

                if (Pf::COMPLETE_PROOF || proof.score() > alpha) && proof.score().is_win() {
                    let response_eval = td.evaluator.evaluate(&state.board).into();

                    td.tt.store(
                        state.board.hash_key,
                        response_pos.into(),
                        TTDepth::Proven,
                        Some(ScoreKind::UpperBound),
                        response_eval,
                        transposition_table::encode_mate_distance(-proof.score(), ply + 1).into(),
                        context.is_pv,
                    );
                }

                if Pf::COMPLETE_PROOF && proof.score().is_win() {
                    if three_four_fork_proof {
                        proof = Pf::entry(four_pos, ply + 5);
                    } else {
                        proof.push_pair(response_pos, four_pos);
                    }
                }

                proof
            };

            td.undo(state, four_pos);

            if td.is_aborted() {
                return Pf::abort();
            }

            let score = proof.score();
            if score > best_score {
                best_score = score;
                best_proof = proof;

                if score > alpha {
                    best_move = four_pos.into();
                    alpha = score;

                    if context.is_pv {
                        if let Some(response) = searched_response.ok() {
                            pv.update_pair(four_pos, response, &child_pv);
                        } else {
                            pv.set(four_pos);
                        }
                    }
                }
            }

            if !Pf::COMPLETE_PROOF && alpha >= beta {
                break;
            }

            if Pf::COMPLETE_PROOF && best_score.is_win() {
                break;
            }
        }
    }

    if td.is_aborted() {
        return Pf::abort();
    }

    let mut score_kind = if Pf::COMPLETE_PROOF {
        best_score.is_win().then_some(ScoreKind::LowerBound)
    } else {
        Some(ScoreKind::from_alpha_beta(best_score, original_alpha, beta))
    };

    let depth = if best_score.is_win() && matches!(score_kind, Some(ScoreKind::LowerBound | ScoreKind::Exact))
        || best_score.is_lose() && matches!(score_kind, Some(ScoreKind::UpperBound | ScoreKind::Exact))
    {
        score_kind = Some(if best_score.is_win() { ScoreKind::LowerBound } else { ScoreKind::UpperBound });
        TTDepth::Proven
    } else if escape_vcf {
        return best_proof;
    } else {
        TTDepth::Quiescence(quiescence_depth)
    };

    td.tt.store(
        state.board.hash_key,
        best_move,
        depth,
        score_kind,
        cached_eval,
        if score_kind.is_some() {
            transposition_table::encode_mate_distance(best_score, ply).into()
        } else {
            MaybeScore::NONE
        },
        tt_pv,
    );

    best_proof
}
