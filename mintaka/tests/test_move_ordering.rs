#[cfg(test)]
mod test_movegen {
    use mintaka::config::{Config, SearchObjective};
    use mintaka::game_state::GameState;
    use mintaka::memo::history_table::HistoryTable;
    use mintaka::memo::lmr_table::LmrTable;
    use mintaka::memo::transposition_table::TranspositionTable;
    use mintaka::movegen::move_list::MainMoveEntry;
    use mintaka::movegen::move_picker::MovePicker;
    use mintaka::thread_data::ThreadData;
    use mintaka::thread_type::WorkerThread;
    use rusty_renju::history::History;
    use rusty_renju::notation::pos;
    use rusty_renju::notation::pos::MaybePos;
    use rusty_renju::notation::rule::RuleKind;
    use rusty_renju::utils::empty::Empty;
    use std::sync::atomic::{AtomicBool, AtomicU32};
    use std::time::Instant;

    macro_rules! test_move_ordering {
        ($history:literal) => {{
            let config = Config::default();
            let history: History = $history.parse().unwrap();

            let state: GameState<{ RuleKind::Renju }> = history.into();

            let tt = TranspositionTable::new_with_size(config.tt_size);
            let lmr_table = LmrTable::build(config.workers);
            let ht = HistoryTable::empty();

            let global_counter_in_1k = AtomicU32::new(0);
            let aborted = AtomicBool::new(false);

            let mut td = ThreadData::new(
                WorkerThread::<Instant>::default(), 0,
                SearchObjective::Best,
                config,
                &state.board,
                tt.view(),
                &lmr_table,
                ht,
                &aborted,
                &global_counter_in_1k
            );

            let mut move_picker = MovePicker::init_new(MaybePos::NONE, None, false);

            let mut heatmap = [f32::NAN; pos::BOARD_SIZE];
            while let Some(MainMoveEntry { pos, ordering_score: score, .. }) = move_picker.next(&mut td, &state) {
                heatmap[pos.idx_usize()] = score as f32;

                print!("{:?}, ", (pos, score));
            }

            println!("\n{}", state.board.to_string_with_heatmap(heatmap, true));
        }};
    }

    #[test]
    fn move_ordering() {
        test_move_ordering!("h8h7h6k7j8");
    }

}
