#![feature(test)]

extern crate test;

mod bench_endgame {
    use indoc::indoc;
    use mintaka::config::{Config, SearchObjective};
    use mintaka::memo::history_table::HistoryTable;
    use mintaka::memo::lmr_table::LmrTable;
    use mintaka::memo::transposition_table::TranspositionTable;
    use mintaka::search_endgame::{EndgameSearchKind, endgame_proof};
    use mintaka::thread_data::ThreadData;
    use mintaka::thread_type::WorkerThread;
    use rusty_renju::board;
    use rusty_renju::board::Board;
    use rusty_renju::game_state::GameState;
    use rusty_renju::notation::rule::RuleKind;
    use rusty_renju::utils::byte_size::ByteSize;
    use rusty_renju::utils::empty::Empty;
    use std::sync::atomic::{AtomicBool, AtomicU32};
    use std::time::Instant;
    use test::Bencher;

    fn bench_vcf(b: &mut Bencher, board: Board<{ RuleKind::Renju }>, expect_vcf: bool) {
        let mut state = GameState::try_from(board).unwrap();
        let tt = TranspositionTable::new_with_size(ByteSize::from_kib(8));
        let global_counter_in_1k = AtomicU32::new(0);
        let aborted = AtomicBool::new(false);

        let config = Config::default();
        let lmr_table = LmrTable::build(config.workers);
        let mut td = ThreadData::new(
            WorkerThread::<Instant>::default(), 0, SearchObjective::Best, config,
            &state.board, tt.view(), &lmr_table, HistoryTable::empty(), &aborted, &global_counter_in_1k,
        );

        b.iter(|| {
            let proof = endgame_proof::<{ RuleKind::Renju }, { EndgameSearchKind::VCF }>(
                &mut td, &mut state,
            );
            tt.clear();

            assert_eq!(proof.is_some(), expect_vcf);
        });
    }

    #[bench]
    fn white_vcf(b: &mut Bencher) {
        let case = board!(indoc! {"\
           A B C D E F G H I J K L M N O
        15 . . . . . . . . . . . . . . . 15
        14 . . . . . . . . . . . . . . . 14
        13 . . . . O X . . O . . . . . . 13
        12 . . . . . . . O . . . . . . . 12
        11 . . . . O . X . . . . . . . . 11
        10 . O . X . . O X O . . . . . . 10
         9 . . X X O . O X O . . . . . . 9
         8 . . . X X O . X X . . . . . . 8
         7 . . . . X . . . . . . . . . . 7
         6 . . . . . . . O X . . . . . . 6
         5 . . . . . . . . . . . . . . . 5
         4 . . . . . . . . . . . . . . . 4
         3 . . . . . . . . . . . . . . . 3
         2 . . . . . . . . . . . . . . . 2
         1 . . . . . . . . . . . . . . . 1
           A B C D E F G H I J K L M N O"
        });

        bench_vcf(b, case, true);
    }

    #[bench]
    fn white_reject_vcf(b: &mut Bencher) {
        let case = board!(indoc! {"\
           A B C D E F G H I J K L M N O
        15 . . . . . . . . . . . . . . . 15
        14 . . . . . . . . . . . . . . . 14
        13 . . . . . X . . O . . . . . . 13
        12 . . . . . . . O . . . . . . . 12
        11 . . . . O . X . . . . . . . . 11
        10 . O . X . . O X O . . . . . . 10
         9 . . X X O . O X O . . . . . . 9
         8 . . . . X O . X X . . . . . . 8
         7 . . . . X . . . . . . . . . . 7
         6 . . . . . . . O X . . . . . . 6
         5 . . . . . . . . . . . . . . . 5
         4 . . . . . . . . . . . . . . . 4
         3 . . . . . . . . . . . . . . . 3
         2 . . . . . . . . . . . . . . . 2
         1 . . . . . . . . . . . . . . . 1
           A B C D E F G H I J K L M N O"
        });

        bench_vcf(b, case, false);
    }

    #[bench]
    fn black_vcf(b: &mut Bencher) {
        let case = board!(indoc! {"\
           A B C D E F G H I J K L M N O
        15 . . . . . . . . . . . . . . . 15
        14 . . . . . . . . . . . . . . . 14
        13 . . . . . . . . . . . . . . . 13
        12 . . . . . . . . . . . . . . . 12
        11 . . . . . . . . . O . . . . . 11
        10 . . . . . X . . . X . . . . . 10
         9 . . . . . O . O . . . O . . . 9
         8 . . O X X . . X . . X . . . . 8
         7 . . . . O . . . . X . . . . . 7
         6 . . . . . X O . . . . O . . . 6
         5 . . . . . . . . . . . . . . . 5
         4 . . . . . . . X . . . . . . . 4
         3 . . . . . . O . . . . . . . . 3
         2 . . . . . . . . . . . . . . . 2
         1 . . . . . . . . . . . . . . . 1
           A B C D E F G H I J K L M N O"
        });

        bench_vcf(b, case, true);
    }

    #[bench]
    fn black_reject_vcf(b: &mut Bencher) {
        let case = board!(indoc! {"\
           A B C D E F G H I J K L M N O
        15 . . . . . . . . . . . . . . . 15
        14 . . . . . . . . . . . . . . . 14
        13 . . . . . . . . . . . . . . . 13
        12 . . . . . . . . . . . . . . . 12
        11 . . . . . . . . . . . . . . . 11
        10 . . . . . X . . . . . . . . . 10
         9 . . . . . O . O . . . O . . . 9
         8 . . O X X . . X . . X . . . . 8
         7 . . . . O . . . . X . . . . . 7
         6 . . . . . X O . . . . O . . . 6
         5 . . . . . . . . . . . . . . . 5
         4 . . . . . . . X . . . . . . . 4
         3 . . . . . . O . . . . . . . . 3
         2 . . . . . . . . . . . . . . . 2
         1 . . . . . . . . . . . . . . . 1
           A B C D E F G H I J K L M N O"
        });

        bench_vcf(b, case, false);
    }

}
