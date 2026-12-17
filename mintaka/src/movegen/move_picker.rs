use crate::game_state::GameState;
use crate::movegen::move_generator;
use crate::movegen::move_list::{MainMoveEntry, MainMoveList, MoveList};
use crate::thread_data;
use crate::thread_data::ThreadData;
use crate::thread_type::ThreadType;
use rusty_renju::bitfield::Bitfield;
use rusty_renju::notation::pos::{MaybePos, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::utils::empty::Empty;
use std::cmp::PartialEq;
use crate::memo::history_table::MAX_HISTORY_SCORE;

#[derive(Eq, PartialEq, Copy, Clone)]
pub enum ThreatComplexKind {
    ForkFour(Bitfield),
    ForkThreeFour(Bitfield),
}

impl ThreatComplexKind {
    fn bitfield(self) -> Bitfield {
        match self {
            ThreatComplexKind::ForkFour(field) => field,
            ThreatComplexKind::ForkThreeFour(field) => field,
        }
    }
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum MoveStage {
    TT,
    Killer,
    Generate,
    HighHistory,
    Policy,
    Moves,
}

pub struct MovePicker<const R: RuleKind> {
    threat_kind: Option<ThreatComplexKind>,
    stage: MoveStage,
    moves_buffer: MainMoveList,
    tt_move: MaybePos,
    killer_moves: [MaybePos; thread_data::KILLER_MOVE_SLOTS],
    occupied_moves: Bitfield,
    skip_lp_quiets: bool,
    use_policy: bool,
}

impl<const R: RuleKind> MovePicker<R> {
    pub fn init_new(
        tt_move: MaybePos,
        killer_moves: [MaybePos; thread_data::KILLER_MOVE_SLOTS],
        threat_kind: Option<ThreatComplexKind>,
    ) -> Self {
        Self {
            threat_kind,
            stage: MoveStage::TT,
            moves_buffer: MoveList::empty(),
            tt_move,
            killer_moves,
            occupied_moves: Bitfield::empty(),
            skip_lp_quiets: false,
            use_policy: false,
        }
    }

    pub fn skip_lp_quiets(&mut self) {
        self.skip_lp_quiets = true;
        self.moves_buffer.retain(|entry| !entry.lp_quiet);
    }

    pub fn set_policy(&mut self, enabled: bool) {
        self.use_policy = enabled
            && cfg!(feature = "neural-eval")
            && !cfg!(feature = "disable-neural-eval-policy")
    }

    pub fn next(
        &mut self,
        td: &mut ThreadData<R, impl ThreadType>,
        state: &GameState<R>,
    ) -> Option<MainMoveEntry> {
        loop {
            match self.stage {
                MoveStage::TT => {
                    self.stage = MoveStage::Killer;

                    if let Some(tt_move) = self.tt_move.ok()
                        && self.is_forced_legal(state, tt_move)
                    {
                        self.occupied_moves.set(tt_move);

                        return Some(MainMoveEntry {
                            pos: tt_move,
                            score: move_generator::TT_MOVE_SCORE,
                            lp_quiet: false,
                            history_score: None,
                            policy_bonus: 0,
                        });
                    }
                }
                MoveStage::Killer => {
                    loop {
                        let Some(killer_move) = self.killer_moves[0].ok() else {
                            self.stage = MoveStage::Generate;

                            break;
                        };

                        self.killer_moves[0] = self.killer_moves[1];
                        self.killer_moves[1] = MaybePos::NONE;

                        if self.occupied_moves.is_cold(killer_move)
                            && self.is_forced_legal(state, killer_move)
                        {
                            self.occupied_moves.set(killer_move);

                            return Some(MainMoveEntry {
                                pos: killer_move,
                                score: move_generator::KILLER_MOVE_SCORE,
                                lp_quiet: false,
                                history_score: None,
                                policy_bonus: 0,
                            });
                        }
                    }
                }
                MoveStage::Generate => {
                    if let Some(threat_kind) = self.threat_kind {
                        let responses = threat_kind.bitfield()
                            | state.board.patterns.indexes[state.board.player_color].closed_fours;

                        move_generator::generate_moves::<_, true>(&mut self.moves_buffer, td, state, responses);
                    } else {
                        let field = state.board.legal_field(state.board.player_color) 
                            & state.movegen_window.movegen_field;

                        move_generator::generate_moves::<_, false>(&mut self.moves_buffer, td, state, field);
                    }

                    if self.skip_lp_quiets {
                        self.moves_buffer.retain(|entry| !entry.lp_quiet);
                    }

                    if self.use_policy && self.threat_kind.is_none() {
                        self.moves_buffer.retain(|entry| self.occupied_moves.is_cold(entry.pos));
                        self.stage = MoveStage::HighHistory;
                        continue;
                    }

                    self.stage = MoveStage::Moves;
                }
                MoveStage::HighHistory => {
                    if let Some(index) = self.moves_buffer.find_best_index()
                        && let entry = self.moves_buffer.moves[index]
                        && entry.history_score.is_some_and(|score| score as i32 >= MAX_HISTORY_SCORE / 4)
                    {
                        self.moves_buffer.consume_index(index);
                        self.occupied_moves.set(entry.pos);
                        return Some(entry);
                    }

                    self.stage = MoveStage::Policy;
                }
                MoveStage::Policy => {
                    #[cfg(feature = "neural-eval")]
                    for entry in self.moves_buffer.iter_mut() {
                        entry.policy_bonus = td.evaluator.policy_ordering_bonus(&state.board, entry.pos);
                    }

                    self.stage = MoveStage::Moves;
                }
                MoveStage::Moves => {
                    while let Some(entry) = self.moves_buffer.consume_best() {
                        if self.skip_lp_quiets && entry.lp_quiet {
                            continue;
                        }

                        if self.occupied_moves.is_hot(entry.pos) {
                            continue;
                        }

                        self.occupied_moves.set(entry.pos);

                        return Some(entry);
                    }

                    return None;
                }
            }
        }
    }

    fn is_forced_legal(&self, state: &GameState<R>, pos: Pos) -> bool {
        if let Some(threat_kind) = self.threat_kind {
            threat_kind.bitfield().is_hot(pos)
                || state.board.patterns.field[state.board.player_color][pos.idx_usize()].has_closed_four()
        } else {
            true
        }
    }
}
