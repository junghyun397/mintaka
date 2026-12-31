use crate::config::{Config, SearchObjective};
use crate::memo::history_table::HistoryTable;
use crate::memo::lmr_table::LmrTable;
use crate::memo::transposition_table::TranspositionTable;
use crate::protocol::nodes::Nodes;
use crate::protocol::response::NullResponseSender;
use crate::protocol::time::TimeUnit;
use crate::protocol::timer::Timer;
use crate::search_endgame;
use crate::search_endgame::EndgameSearchKind;
use crate::thread_data::ThreadData;
use crate::thread_type::MainThread;
use crate::time_manager::TimeManager;
use crate::utils::depth::Depth;
use rusty_renju::game_state::GameState;
use rusty_renju::notation::pos::Pos;
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::utils::byte_size::ByteSize;
use rusty_renju::utils::empty::Empty;
use std::sync::{Arc, LazyLock};
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::time::{Duration, Instant};

pub struct EndgameSolution {
    pub sequence: Option<Vec<Pos>>,
    pub elapsed: Duration,
    pub nodes: Nodes,
}

pub fn solve_endgame<const R: RuleKind>(
    mut state: GameState<R>,
    search_kind: EndgameSearchKind,
    depth_limit: Option<Depth>,
    global_counter_1k: Arc<AtomicU32>,
    aborted: Arc<AtomicBool>,
) -> EndgameSolution {
    let config = Config {
        draw_in: None,
        max_depth: None,
        max_quiescence_depth: depth_limit,
        tt_size: ByteSize::from_mib(1),
        workers: 1,
        pondering: false,
        initial_timer: Timer::infinite(TimeUnit::Nodes),
        spawn_depth_specialist: false,
    };
    
    let tt = TranspositionTable::new_with_size(config.tt_size);
    let ht = Box::new(HistoryTable::empty());

    let start_time = Instant::now();

    static LMR_TABLE: LazyLock<LmrTable> = LazyLock::new(|| LmrTable::build(1));

    let mut td = ThreadData::new(
        MainThread::new(
            NullResponseSender,
            TimeManager::init(config.initial_timer, start_time)
        ), 0,
        SearchObjective::Best, config,
        &state.board,
        tt.view(),
        &LMR_TABLE,
        ht,
        &aborted,
        &global_counter_1k,
    );
    
    let sequence = match search_kind {
        EndgameSearchKind::VCF => search_endgame::endgame_proof::<R, { EndgameSearchKind::VCF }>(&mut td, &mut state),
        EndgameSearchKind::VCT => search_endgame::endgame_proof::<R, { EndgameSearchKind::VCT }>(&mut td, &mut state),
        EndgameSearchKind::Forced => unimplemented!(),
    };
    
    let elapsed = start_time.elapsed();

    EndgameSolution { sequence, elapsed, nodes: td.batch_counter.count_local() }
}
