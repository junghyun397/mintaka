use crate::game_state::GameState;
use crate::movegen::move_generator;
use crate::movegen::move_list::{MainMoveEntry, MainMoveList, MoveList};
use crate::thread_data::ThreadData;
use crate::thread_type::ThreadType;
use rusty_renju::bitfield::Bitfield;
use rusty_renju::notation::pos::{MaybePos, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::utils::empty::Empty;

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
    Generate,
    Moves,
}

pub struct MovePicker<const R: RuleKind> {
    threat_kind: Option<ThreatComplexKind>,
    stage: MoveStage,
    moves_buffer: MainMoveList,
    tt_move: MaybePos,
    leading_score: i16,
    use_policy: bool,
}

impl<const R: RuleKind> MovePicker<R> {
    pub fn init_new(tt_move: MaybePos, threat_kind: Option<ThreatComplexKind>, use_policy: bool) -> Self {
        Self {
            threat_kind,
            stage: MoveStage::TT,
            moves_buffer: MoveList::empty(),
            tt_move,
            leading_score: i16::MIN,
            use_policy,
        }
    }

    pub fn skip_quiets(&mut self) {
        self.moves_buffer.retain(|entry| !entry.is_quiet);
    }

    pub fn update_score_gap(&mut self, score: i16) {
        self.leading_score = self.leading_score.max(score);
    }
    
    pub fn score_gap(&self, score: i16) -> i32 {
        i32::from(self.leading_score) - score as i32
    }

    pub fn next(
        &mut self,
        td: &mut ThreadData<R, impl ThreadType>,
        state: &GameState<R>,
    ) -> Option<MainMoveEntry> {
        loop {
            match self.stage {
                MoveStage::TT => {
                    self.stage = MoveStage::Generate;

                    if let Some(tt_move) = self.tt_move.ok()
                        && self.is_forced_legal(state, tt_move)
                    {
                        return Some(MainMoveEntry {
                            pos: tt_move,
                            ordering_score: move_generator::TT_MOVE_SCORE,
                            is_quiet: move_generator::is_quiet(&state.board, tt_move),
                            history_score: 0,
                        });
                    }
                }
                MoveStage::Generate => {
                    if let Some(threat_kind) = self.threat_kind {
                        let responses = threat_kind.bitfield()
                            | state.board.patterns.indexes[state.board.player].closed_fours;

                        move_generator::generate_moves::<_, true>(&mut self.moves_buffer, td, state, responses, false);
                    } else {
                        let field = state.board.legal_field(state.board.player)
                            & state.movegen_window.movegen_field;

                        move_generator::generate_moves::<_, false>(&mut self.moves_buffer, td, state, field, self.use_policy);
                    }

                    self.stage = MoveStage::Moves;
                }
                MoveStage::Moves => {
                    let entry = self.moves_buffer.consume_best()?;

                    if self.tt_move != entry.pos.into() {
                        return Some(entry);
                    }
                }
            }
        }
    }

    fn is_forced_legal(&self, state: &GameState<R>, pos: Pos) -> bool {
        if let Some(threat_kind) = self.threat_kind {
            threat_kind.bitfield().is_hot(pos)
                || state.board.patterns.field[state.board.player][pos.idx_usize()].has_closed_four()
        } else {
            true
        }
    }
}
