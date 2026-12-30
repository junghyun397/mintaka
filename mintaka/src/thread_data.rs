use crate::batch_counter::BatchCounter;
use crate::config::{Config, SearchObjective};
use crate::eval::Evaluator;
use crate::game_state::{GameState, RecoveryState};
use crate::memo::history_table::HistoryTable;
use crate::memo::lmr_table::LmrTable;
use crate::memo::transposition_table::TTView;
use crate::principal_variation::PrincipalVariation;
use crate::search::SearchResult;
use crate::thread_type::ThreadType;
use crate::utils::depth;
use crate::utils::depth::Depth;
use crate::utils::score_kind::ScoreKind;
use rusty_renju::board::{Board, PatternSnapshot};
use rusty_renju::notation::pos;
use rusty_renju::notation::pos::{MaybePos, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::notation::score::{MaybeScore, Score};
use std::cmp::Reverse;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use rusty_renju::utils::empty::Empty;

pub const KILLER_MOVE_SLOTS: usize = 2;

#[derive(Copy, Clone)]
pub struct RootMove {
    pub pos: Pos,
    pub nodes: u64,
    pub score: Score,
    pub score_kind: ScoreKind,
    pub pv: PrincipalVariation,
    pub depth: Depth,
    pub selective_depth: Depth,
}

impl RootMove {
    pub fn new(pos: Pos) -> Self {
        let mut pv = PrincipalVariation::empty();
        pv.set(pos);

        Self {
            pos,
            nodes: 0,
            score: Score::NEG_INF,
            score_kind: ScoreKind::UpperBound,
            pv,
            depth: Depth::ZERO,
            selective_depth: Depth::ZERO,
        }
    }

    pub fn update(
        &mut self,
        score: Score,
        child_pv: &PrincipalVariation,
        depth: Depth,
        selective_depth: Depth,
        alpha: Score,
        beta: Score,
    ) {
        self.score = score;

        self.score_kind = ScoreKind::from_alpha_beta(score, alpha, beta);

        self.pv.update(self.pos, child_pv);
        self.depth = depth;
        self.selective_depth = selective_depth;
    }
}

impl From<&RootMove> for SearchResult {
    fn from(root_move: &RootMove) -> Self {
        SearchResult {
            score: root_move.score,
            pv: root_move.pv,
            depth: root_move.depth,
            selective_depth: root_move.selective_depth,
        }
    }
}

#[derive(Debug, Copy, Clone)]
pub struct SearchFrame {
    pub pos: MaybePos,
    pub static_eval: MaybeScore,
    pub on_pv: bool,
    pub excluded_move: MaybePos,
}

impl SearchFrame {
    pub const EMPTY: Self = Self {
        pos: MaybePos::NONE,
        static_eval: MaybeScore::NONE,
        on_pv: false,
        excluded_move: MaybePos::NONE,
    };
}

#[derive(Clone)]
pub struct ThreadData<'a, const R: RuleKind, TH: ThreadType> {
    pub thread_type: TH,
    pub search_objective: SearchObjective,
    pub tid: u32,
    pub config: Config,

    pub evaluator: Evaluator<R>,

    pub tt: TTView<'a>,
    pub lmr_table: &'a LmrTable,
    pub ht: Box<HistoryTable>,
    pub ss: Box<[SearchFrame; depth::MAX_PLY_SLOTS]>,
    recovery_states: Box<[RecoveryState; depth::MAX_PLY_SLOTS]>,
    pub pattern_snapshots: Box<[PatternSnapshot; depth::MAX_PLY_SLOTS]>,
    snapshot_valid: bool,
    pub killers: Box<[[MaybePos; KILLER_MOVE_SLOTS]; depth::MAX_PLY_SLOTS]>,
    #[cfg(feature = "enable-pmu")]
    pub pmu: Box<[Pmu; depth::MAX_PLY_SLOTS]>,

    pub root_moves: Vec<RootMove>,
    pub root_indexes: [u8; pos::BOARD_SIZE],
    pub singular_root: bool,

    pub batch_counter: BatchCounter<'a>,
    aborted: &'a AtomicBool,

    pub selective_depth: Depth,

    pub ply: usize,
}

impl<'a, const R: RuleKind, TH: ThreadType> ThreadData<'a, R, TH> {
    pub fn new(
        thread_type: TH,
        tid: u32,
        search_objective: SearchObjective,
        config: Config,
        _board: &Board<R>,
        tt: TTView<'a>,
        lmr_table: &'a LmrTable,
        ht: impl Into<Box<HistoryTable>>,
        aborted: &'a AtomicBool,
        global_counter_in_1k: &'a AtomicU32,
    ) -> Self {
        Self {
            thread_type,
            search_objective,
            tid,
            config,
            tt,
            lmr_table,
            #[cfg(feature = "neural-eval")]
            evaluator: Evaluator::new(),
            #[cfg(not(feature = "neural-eval"))]
            evaluator: Evaluator::new(_board),
            ht: ht.into(),
            ss: Box::new([SearchFrame::EMPTY; depth::MAX_PLY_SLOTS]),
            pattern_snapshots: Box::new([PatternSnapshot::EMPTY; depth::MAX_PLY_SLOTS]),
            snapshot_valid: false,
            recovery_states: Box::new([RecoveryState::EMPTY; depth::MAX_PLY_SLOTS]),
            killers: Box::new([[MaybePos::NONE; 2]; depth::MAX_PLY_SLOTS]),
            #[cfg(feature = "enable-pmu")]
            pmu: Box::new([Pmu::EMPTY; depth::MAX_PLY_SLOTS]),
            root_moves: Vec::with_capacity(pos::BOARD_SIZE),
            root_indexes: [u8::MAX; pos::BOARD_SIZE],
            singular_root: false,
            batch_counter: BatchCounter::new(global_counter_in_1k),
            aborted,
            selective_depth: Depth::ZERO,
            ply: 0,
        }
    }

    pub fn clear_root_moves(&mut self) {
        self.root_moves.clear();
        self.root_indexes.fill(u8::MAX);
    }

    pub fn ensure_root_move(&mut self, pos: Pos) {
        if self.root_indexes[pos.idx_usize()] == u8::MAX {
            self.root_indexes[pos.idx_usize()] = self.root_moves.len() as u8;
            self.root_moves.push(RootMove::new(pos));
        }
    }

    pub fn sort_root_moves(&mut self) {
        self.root_moves.sort_by_key(|root_move| Reverse((
            root_move.score_kind != ScoreKind::UpperBound,
            root_move.depth,
            root_move.score,
        )));

        for (index, root_move) in self.root_moves.iter().enumerate() {
            self.root_indexes[root_move.pos.idx_usize()] = index as u8;
        }
    }

    pub fn check_search_limit(&self) {
        if TH::IS_MAIN 
            && self.thread_type
                .time_manager()
                .is_hard_limit_reached(&self.batch_counter) 
        {
            self.set_aborted();
        }
    }

    pub fn check_search_limit_conditional(&self) {
        if self.batch_counter.buffer_zero() {
            self.check_search_limit();
        }
    }

    pub fn set_aborted(&self) {
        self.aborted.store(true, Ordering::Relaxed);
    }

    pub fn is_aborted(&self) -> bool {
        self.aborted.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn play(&mut self, state: &mut GameState<R>, pos: Pos) {
        if !self.snapshot_valid {
            state.board.record_pattern_snapshot(&mut self.pattern_snapshots[self.ply]);
        }

        let recovery_slot = &mut self.recovery_states[self.ply];
        state.play_into(pos, recovery_slot);

        #[cfg(feature = "neural-eval")]
        self.evaluator.play(pos, &recovery_slot.delta_cache.artifact);
        #[cfg(not(feature = "neural-eval"))]
        self.evaluator.play(&state.board, &recovery_slot.delta_cache.artifact, pos);

        self.ply += 1;
        self.snapshot_valid = false;
        self.ss[self.ply].pos = pos.into();
    }

    #[inline]
    pub fn undo(&mut self, state: &mut GameState<R>, _pos: Pos) {
        self.ply -= 1;
        state.undo_from(&self.recovery_states[self.ply], &self.pattern_snapshots[self.ply]);

        self.snapshot_valid = true;

        #[cfg(feature = "neural-eval")]
        self.evaluator.undo(_pos, &self.recovery_states[self.ply].delta_cache.artifact);
        #[cfg(not(feature = "neural-eval"))]
        self.evaluator.undo();
    }

    pub fn push_killer(&mut self, pos: Pos) {
        if self.killers[self.ply].contains(&pos.into()) {
            return;
        }

        self.killers[self.ply][1] = self.killers[self.ply][0];
        self.killers[self.ply][0] = pos.into();
    }

    pub fn clear_killer(&mut self) {
        if self.ply + 2 < depth::MAX_PLY {
            self.killers[self.ply + 2] = [MaybePos::NONE; 2];
        }
    }
}
