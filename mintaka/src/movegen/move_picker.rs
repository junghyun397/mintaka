use crate::game_state::GameState;
use crate::movegen::move_generator;
use crate::movegen::move_list::{MainMoveEntry, MainMoveList, MoveList};
use crate::thread_data::ThreadData;
use crate::thread_type::ThreadType;
use rusty_renju::bitfield::Bitfield;
use rusty_renju::notation::pos::MaybePos;
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::utils::empty::Empty;

#[derive(Copy, Clone, Eq, PartialEq)]
enum MoveStage {
    TT,
    Generate,
    Moves,
}

pub struct MovePicker<const R: RuleKind> {
    threat_responses: Option<Bitfield>,
    stage: MoveStage,
    moves_buffer: MainMoveList,
    tt_move: MaybePos,
    use_policy: bool,
}

impl<const R: RuleKind> MovePicker<R> {
    pub fn init_new(tt_move: MaybePos, threat_responses: Option<Bitfield>, use_policy: bool) -> Self {
        Self {
            threat_responses,
            stage: MoveStage::TT,
            moves_buffer: MoveList::empty(),
            tt_move,
            use_policy,
        }
    }

    pub fn skip_quiets(&mut self) {
        self.moves_buffer.retain(|entry| !entry.is_quiet);
    }

    pub fn next(
        &mut self,
        td: &mut ThreadData<R, impl ThreadType>,
        state: &GameState<R>,
    ) -> Option<(i16, MainMoveEntry)> {
        loop {
            match self.stage {
                MoveStage::TT => {
                    self.stage = MoveStage::Generate;

                    if let Some(tt_move) = self.tt_move.ok()
                        && self.threat_responses.is_none_or(|field| field.is_hot(tt_move))
                    {
                        return Some((move_generator::TT_MOVE_SCORE, MainMoveEntry {
                            pos: tt_move,
                            is_quiet: move_generator::is_quiet(&state.board, tt_move),
                            history_score: 0,
                            policy_score: 0,
                        }));
                    }
                }
                MoveStage::Generate => {
                    let field = self.threat_responses.unwrap_or_else(|| {
                        state.movegen_window.movegen_field & state.board.legal_field(state.board.player)
                    });

                    move_generator::generate_moves(&mut self.moves_buffer, td, state, field, self.use_policy);

                    self.stage = MoveStage::Moves;
                }
                MoveStage::Moves => {
                    let (score, entry) = self.moves_buffer.consume_best()?;

                    if self.tt_move != entry.pos.into() {
                        return Some((score, entry));
                    }
                }
            }
        }
    }
}
