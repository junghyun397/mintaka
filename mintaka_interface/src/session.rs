use mintaka::config::{Config, SearchObjective};
use mintaka::game_agent::{GameAgent, GameError};
use mintaka::protocol::command::Command;
use mintaka::protocol::response::{CallBackResponseSender, Response};
use mintaka::protocol::results::{BestMove, CommandResult};
use mintaka::protocol::time::{TimeUnit, TimeValue};
use mintaka::protocol::timer::Timer;
use rusty_renju::game_state::GameState;
use rusty_renju::notation::pos::MaybePos;
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::utils::byte_size::ByteSize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::time::Instant;

pub enum ConfigCommand {
    TimeUnit(TimeUnit),
    TotalTime(Option<u64>),
    IncrementTime(u64),
    TurnTime(Option<u64>),
    Workers(Option<u32>),
    ResizeTT(ByteSize),
}

pub struct Session<const R: RuleKind> {
    agent: GameAgent<R>,
    config: Config,
    timer: Timer,
    aborted: Arc<AtomicBool>,
    on_response: fn(Response),
}

impl<const R: RuleKind> Session<R> {
    pub fn new(
        config: Config,
        state: GameState<R>,
        aborted: Arc<AtomicBool>,
        on_response: fn(Response),
    ) -> Self {
        Self {
            agent: GameAgent::from_state(config, state),
            config,
            timer: config.initial_timer,
            aborted,
            on_response,
        }
    }

    pub fn state(&self) -> &GameState<R> {
        self.agent.state()
    }

    pub fn load(&mut self, state: GameState<R>) {
        self.agent.reinit_from_state(state);
    }

    pub fn timer(&self) -> Timer {
        self.timer
    }

    pub fn initial_timer(&self) -> Timer {
        self.config.initial_timer
    }

    pub fn command(&mut self, command: Command) -> Result<CommandResult, GameError> {
        self.agent.command(command)
    }

    pub fn play(&mut self, pos: MaybePos) -> Result<CommandResult, GameError> {
        self.command(Command::Play {
            hash: self.state().board.hash_key,
            pos,
            draw_in: self.config.draw_in,
        })
    }

    pub fn undo(&mut self) -> Result<CommandResult, GameError> {
        self.command(Command::Undo { hash: self.state().board.hash_key })
    }

    pub fn launch(&mut self, objective: SearchObjective) -> BestMove {
        self.agent.launch::<Instant>(
            self.config,
            self.timer,
            objective,
            CallBackResponseSender::new(self.on_response),
            Arc::new(AtomicU32::new(0)),
            self.aborted.clone(),
        )
    }

    pub fn apply_turn(&mut self, best: &BestMove) {
        self.timer.consume(best.run_time(self.timer.time_unit));
        self.timer.apply_increment();
    }

    pub fn configure(&mut self, command: ConfigCommand) -> Result<(), GameError> {
        let time_unit = self.timer.time_unit;
        let time_value = |value| TimeValue::from_input_in_1k_or_ms(value, time_unit);

        match command {
            ConfigCommand::TimeUnit(unit) => {
                self.timer.time_unit = unit;
            }
            ConfigCommand::TotalTime(total) => {
                self.timer.total_remaining = total.map(time_value);
            }
            ConfigCommand::IncrementTime(increment) => {
                self.timer.increment = time_value(increment);
                self.config.initial_timer.increment = self.timer.increment;
            }
            ConfigCommand::TurnTime(turn) => {
                self.timer.turn = turn.map(time_value);
                self.config.initial_timer.turn = self.timer.turn;
            }
            ConfigCommand::Workers(workers) => {
                self.config.workers = workers.unwrap_or_else(||
                    std::thread::available_parallelism().map_or(1, |n| n.get()) as u32
                );
            }
            ConfigCommand::ResizeTT(size) => {
                self.command(Command::RebuildTT(size))?;
                self.config.tt_size = size;
            }
        }

        Ok(())
    }
}
