use crate::config::{Config, SearchObjective};
use crate::memo::history_table::HistoryTable;
use crate::memo::lmr_table::LmrTable;
use crate::memo::transposition_table::{TTImportError, TranspositionTable};
use crate::protocol::command::Command;
pub use crate::protocol::response::{ComputingResource, Response, ResponseSender};
use crate::protocol::results::{BestMove, CommandResult, GameResult};
use crate::protocol::timer::Timer;
use crate::search::iterative_deepening;
use crate::thread_data::ThreadData;
use crate::thread_type::{MainThread, WorkerThread};
use crate::time_manager::TimeManager;
use crate::utils::monotonic_clock::MonotonicClock;
use rusty_renju::board_io::BoardDeserializeError;
use rusty_renju::game_state::GameState;
use rusty_renju::notation::pos;
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::utils::empty::Empty;
use std::fmt::{Display, Formatter};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[cfg(not(feature = "rayon"))]
macro_rules! search_scope {
    ($body:expr) => {
        std::thread::scope($body)
    };
}

#[cfg(feature = "rayon")]
macro_rules! search_scope {
    ($body:expr) => {
        rayon::in_place_scope($body)
    };
}

#[cfg(not(feature = "rayon"))]
fn spawn_search_worker<'scope, 'env, F>(scope: &'scope std::thread::Scope<'scope, 'env>, worker: F)
where F: FnOnce() + Send + 'scope {
    scope.spawn(worker);
}

#[cfg(feature = "rayon")]
fn spawn_search_worker<'scope, F>(scope: &rayon::Scope<'scope>, worker: F)
where F: FnOnce() + Send + 'scope {
    scope.spawn(move |_| worker());
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GameError {
    RuleKindMismatch,
    HashMismatch,
    StoneAlreadyExist,
    StoneDoesNotExist,
    StoneColorMismatch,
    ForbiddenMove,
    HistoryFull,
    NoHistoryToUndo,
    NoTimeManagement,
}

impl From<BoardDeserializeError> for GameError {
    fn from(error: BoardDeserializeError) -> Self {
        match error {
            BoardDeserializeError::RuleKindMismatch => Self::RuleKindMismatch,
            BoardDeserializeError::HashMismatch => Self::HashMismatch,
        }
    }
}

impl Display for GameError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            GameError::RuleKindMismatch => write!(f, "rule kind mismatch"),
            GameError::HashMismatch => write!(f, "hash mismatch"),
            GameError::StoneAlreadyExist => write!(f, "stone already exist"),
            GameError::StoneDoesNotExist => write!(f, "stone does not exist"),
            GameError::StoneColorMismatch => write!(f, "stone color mismatch"),
            GameError::ForbiddenMove => write!(f, "forbidden move"),
            GameError::HistoryFull => write!(f, "history is full"),
            GameError::NoHistoryToUndo => write!(f, "no history to undo"),
            GameError::NoTimeManagement => write!(f, "no time management"),
        }
    }
}

impl std::error::Error for GameError {}

#[cfg_attr(feature = "serde", derive(serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "GameAgentData<R>"))]
pub struct GameAgent<const R: RuleKind> {
    state: GameState<R>,
    tt: TranspositionTable,
    ht: Box<HistoryTable>,
    lmr_table: Box<LmrTable>,
}

impl<const R: RuleKind> GameAgent<R> {
    pub fn new(config: Config) -> Self {
        Self::from_state(config, GameState::empty())
    }

    pub fn from_state(config: Config, state: GameState<R>) -> Self {
        let tt = TranspositionTable::new_with_size(config.tt_size);
        
        let lmr_table = Box::new(LmrTable::build(config.workers));

        Self {
            state,
            tt,
            ht: Box::new(HistoryTable::empty()),
            lmr_table,
        }
    }

    pub fn state(&self) -> &GameState<R> {
        &self.state
    }

    pub fn reinit_from_state(&mut self, state: GameState<R>) {
        self.state = state;

        self.tt.clear();
        *self.ht = HistoryTable::empty();
    }

    pub fn command(&mut self, command: Command) -> Result<CommandResult, GameError> {
        match command {
            Command::Play { hash, pos, draw_in } => {
                if hash != self.state.board.hash_key {
                    return Err(GameError::HashMismatch);
                }
                
                if self.state.history.is_full() {
                    return Err(GameError::HistoryFull);
                }

                if let Some(pos) = pos.ok() {
                    if !self.state.board.is_pos_empty(pos) {
                        return Err(GameError::StoneAlreadyExist);
                    }

                    if !self.state.board.is_legal_move(pos) {
                        return Err(GameError::ForbiddenMove);
                    }

                    let _: () = self.state.play_mut(pos);

                    if let Some(winner) = self.state.board.find_winner(pos) {
                        return Ok(CommandResult::finished(self.state.board.hash_key, GameResult::Win(winner)));
                    }
                } else {
                    self.state.pass_mut();
                }

                if self.state.board.stones == pos::U8_BOARD_SIZE {
                    return Ok(CommandResult::finished(self.state.board.hash_key, GameResult::Full));
                } else if draw_in.is_some_and(|draw_in| self.state.len() as u32 >= draw_in) {
                    return Ok(CommandResult::finished(self.state.board.hash_key, GameResult::Draw));
                }
            },
            Command::Undo { hash } => {
                if hash != self.state.board.hash_key {
                    return Err(GameError::HashMismatch);
                }

                if self.state.history.last_action().is_none() {
                    return Err(GameError::NoHistoryToUndo);
                }

                let _: () = self.state.undo_mut();
            },
            Command::Set { hash, pos, color } => {
                if hash != self.state.board.hash_key {
                    return Err(GameError::HashMismatch);
                }

                if !self.state.board.is_pos_empty(pos) {
                    return Err(GameError::StoneAlreadyExist);
                }

                if self.state.board.player == color {
                    let _: () = self.state.board.set_mut(pos);
                    self.state.board.switch_player_mut();
                } else {
                    self.state.board.switch_player_mut();
                    let _: () = self.state.board.set_mut(pos);
                }
            },
            Command::Unset { hash, pos, color } => {
                if hash != self.state.board.hash_key {
                    return Err(GameError::HashMismatch);
                }

                match self.state.board.stone_kind(pos) {
                    Some(stone_color) if stone_color == color => {
                        if self.state.board.player == color {
                            self.state.board.switch_player_mut();
                            let _: () = self.state.board.unset_mut(pos);
                        } else {
                            let _: () = self.state.board.unset_mut(pos);
                            self.state.board.switch_player_mut();
                        }
                    },
                    Some(_) => return Err(GameError::StoneColorMismatch),
                    None => return Err(GameError::StoneDoesNotExist),
                }
            },
            Command::Clear => {
                self.reinit_from_state(GameState::empty());
            },
            Command::Init(state) => {
                self.reinit_from_state((*state).try_into()?);
            },
            Command::Sync(state) => {
                self.state = (*state).try_into()?;
            }
            Command::RebuildTT(size)  => {
                self.tt.resize(size);
            },
        };

        Ok(CommandResult::hash(self.state.board.hash_key))
    }

    pub fn batch_command(&mut self, commands: Vec<Command>) -> Result<(u32, CommandResult), (u32, GameError)> {
        let mut command_result = None;

        for (index, command) in commands.into_iter().enumerate() {
            match self.command(command) {
                Ok(CommandResult { hash_key, result: Some(result) }) =>
                    return Ok((index as u32, CommandResult::finished(hash_key, result))),
                Err(error) =>
                    return Err((index as u32, error)),
                Ok(result) => command_result = Some(result),
            }
        }

        Ok(command_result.map(|result| (0, result)).unwrap())
    }

    fn next_computing_resource<CLK: MonotonicClock>(&self, config: Config, timer: Timer, started_time: CLK) -> (ComputingResource, TimeManager<CLK>) {
        let time_manager = TimeManager::init(timer, started_time);

        let resource = ComputingResource {
            workers: config.workers,
            time_unit: timer.time_unit,
            time_limit: time_manager.hard_limit(),
        };

        (resource, time_manager)
    }

    pub fn launch<CLK: MonotonicClock>(
        &mut self,
        config: Config,
        timer: Timer,
        search_objective: SearchObjective,
        response_sender: impl ResponseSender,
        global_counter_in_1k: Arc<AtomicU32>,
        aborted: Arc<AtomicBool>,
    ) -> BestMove {
        let started_time = CLK::now();

        let (computing_resource, time_manager) = self.next_computing_resource(config, timer, started_time);

        global_counter_in_1k.store(0, Ordering::Relaxed);
        aborted.store(false, Ordering::Relaxed);

        response_sender.response(Response::Begins(computing_resource));

        let tt_view = self.tt.view();

        if self.lmr_table.require_rebuild(config.workers) {
            *self.lmr_table = LmrTable::build(config.workers);
        }

        let (main_td, result) = search_scope!(|s| {
            let state = self.state;

            for tid in 1 .. config.workers {
                let mut worker_td = ThreadData::new(
                    WorkerThread::default(), tid,
                    search_objective,
                    config,
                    &state.board,
                    tt_view,
                    &self.lmr_table,
                    self.ht.clone(),
                    &aborted, &global_counter_in_1k
                );

                spawn_search_worker(s, move || {
                    iterative_deepening::<R, WorkerThread<CLK>>(
                        &mut worker_td, state
                    );
                });
            }

            let mut main_td = ThreadData::new(
                MainThread::<CLK, _>::new(
                    response_sender,
                    time_manager,
                ),
                0,
                search_objective,
                config,
                &state.board,
                tt_view,
                &self.lmr_table,
                self.ht.clone(),
                &aborted, &global_counter_in_1k,
            );

            let result = iterative_deepening::<R, MainThread<_, _>>(
                &mut main_td, state
            );

            (main_td, result)
        });

        self.ht = main_td.ht;

        self.tt.increase_age();
        self.ht.increase_age();

        BestMove {
            position_hash: self.state.board.hash_key,
            best_move: result.best_move(),
            score: result.score,
            pv: result.pv,
            depth: result.depth,
            selective_depth: result.selective_depth,
            total_nodes: main_td.batch_counter.count_global(),
            time_elapsed: started_time.elapsed(),
        }
    }
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GameAgentData<const R: RuleKind> {
    state: GameState<R>,
    tt: Vec<u8>,
    ht: Box<HistoryTable>,
}

impl<const R: RuleKind> From<&GameAgent<R>> for GameAgentData<R> {
    fn from(agent: &GameAgent<R>) -> Self {
        Self {
            state: agent.state,
            tt: agent.tt.export(9),
            ht: agent.ht.clone(),
        }
    }
}

impl<const R: RuleKind> TryFrom<GameAgentData<R>> for GameAgent<R> {
    type Error = TTImportError;

    fn try_from(data: GameAgentData<R>) -> Result<Self, Self::Error> {
        let tt = TranspositionTable::import(data.tt)?;

        Ok(Self {
            state: data.state,
            tt,
            ht: data.ht,
            lmr_table: Box::new(LmrTable::build(1)),
        })
    }
}

#[cfg(feature = "serde")]
impl<const R: RuleKind> serde::Serialize for GameAgent<R> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: serde::Serializer {
        GameAgentData::from(self).serialize(serializer)
    }
}
