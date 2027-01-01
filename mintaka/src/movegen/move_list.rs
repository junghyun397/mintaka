use std::mem::MaybeUninit;
use rusty_renju::bitfield::Bitfield;
use rusty_renju::board::Board;
use rusty_renju::notation::pos::{self, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::utils::empty::Empty;

#[derive(Debug, Copy, Clone)]
pub struct MainMoveEntry {
    pub pos: Pos,
    pub policy_score: i16,
    pub history_score: i16,
    pub is_quiet: bool,
}

pub type MainMoveList = MoveList<MainMoveEntry, { pos::BOARD_SIZE }>;

pub type EndgameMoveList = MoveList<Pos, { pos::BOARD_SIZE }>;

#[derive(Debug)]
pub struct MoveList<E: Copy, const N: usize> {
    scores: [MaybeUninit<i16>; N],
    entries: [MaybeUninit<E>; N],
    top: usize,
}

impl<E: Copy, const N: usize> Empty for MoveList<E, N> {
    fn empty() -> Self {
        Self {
            scores: [MaybeUninit::uninit(); N],
            entries: [MaybeUninit::uninit(); N],
            top: 0,
        }
    }
}

impl<E: Copy, const N: usize> MoveList<E, N> {
    pub fn unit(score: i16, entry: E) -> Self {
        let mut moves = Self::empty();
        moves.push(score, entry);
        moves
    }

    pub fn push(&mut self, score: i16, entry: E) {
        self.scores[self.top].write(score);
        self.entries[self.top].write(entry);
        self.top += 1;
    }

    fn scores(&self) -> &[i16] {
        unsafe { self.scores[..self.top].assume_init_ref() }
    }

    fn entry(&self, index: usize) -> &E {
        unsafe { self.entries[..self.top][index].assume_init_ref() }
    }

    pub fn retain(&mut self, keep: impl Fn(&E) -> bool) {
        let mut top = 0;
        for idx in 0 .. self.top {
            if keep(self.entry(idx)) {
                self.scores[top] = self.scores[idx];
                self.entries[top] = self.entries[idx];
                top += 1;
            }
        }
        self.top = top;
    }

    pub fn find_best_index(&mut self) -> Option<usize> {
        if self.top == 0 {
            return None;
        }

        let mut best_idx = 0;
        let mut best_score = i16::MIN;

        for (idx, &score) in self.scores().iter().enumerate() {
            if score > best_score {
                best_score = score;
                best_idx = idx;
            }
        }

        Some(best_idx)
    }

    pub fn consume_best(&mut self) -> Option<(i16, E)> {
        let index = self.find_best_index()?;

        let score = self.scores()[index];
        let entry = *self.entry(index);

        self.consume_index(index);

        Some((score, entry))
    }

    pub fn consume_index(&mut self, index: usize) {
        assert!(index < self.top);

        self.top -= 1;
        self.scores[index] = self.scores[self.top];
        self.entries[index] = self.entries[self.top];
    }
}

pub struct ThreatResponse {
    pub attacks: Bitfield,
    pub direct: Bitfield,
    pub candidates: Bitfield,
}

impl ThreatResponse {
    pub fn build<const R: RuleKind>(
        board: &Board<R>, attacks: Bitfield, direct: Bitfield,
    ) -> Self {
        let extend = board.patterns.indexes[board.player].closed_fours;
        let legal = board.legal_field(board.player);

        Self {
            attacks,
            direct: direct & legal,
            candidates: (direct | extend) & legal,
        }
    }

    pub fn primary(&self) -> Bitfield {
        self.direct & self.attacks
    }

    pub fn all(&self) -> Bitfield {
        self.candidates
    }

    pub fn exclude(&mut self, pos: Pos) {
        self.direct.unset(pos);
        self.candidates.unset(pos);
    }

    pub fn ok(self) -> Option<Self> {
        (!self.candidates.is_empty()).then_some(self)
    }
}
