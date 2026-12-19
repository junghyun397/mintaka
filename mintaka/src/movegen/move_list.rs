use std::ops::{Deref, DerefMut};
use rusty_renju::notation::pos::{self, Pos};
use rusty_renju::utils::empty::Empty;

#[derive(Debug, Copy, Clone)]
pub struct MainMoveEntry {
    pub pos: Pos,
    pub score: i16,
    pub history_score: Option<i16>,
    pub ordering_bonus: i16,
    pub lp_quiet: bool,
}

#[derive(Debug, Copy, Clone)]
pub struct EndgameMoveEntry {
    pub pos: Pos,
    pub score: i16,
}

pub trait MoveEntry: Copy {
    fn ordering_score(&self) -> i16;
}

impl MoveEntry for MainMoveEntry {
    fn ordering_score(&self) -> i16 {
        self.score.saturating_add(self.ordering_bonus)
    }
}

impl MoveEntry for EndgameMoveEntry {
    fn ordering_score(&self) -> i16 {
        self.score
    }
}

pub type MainMoveList = MoveList<MainMoveEntry, { pos::BOARD_SIZE }>;

pub type EndgameMoveList = MoveList<EndgameMoveEntry, { pos::BOARD_SIZE }>;

#[derive(Debug)]
pub struct MoveList<E: MoveEntry, const N: usize> {
    moves: [E; N],
    top: usize,
}

impl<E: MoveEntry, const N: usize> Empty for MoveList<E, N> {
    fn empty() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

impl<E: MoveEntry, const N: usize> Deref for MoveList<E, N> {
    type Target = [E];

    fn deref(&self) -> &Self::Target {
        &self.moves[..self.top]
    }
}

impl<E: MoveEntry, const N: usize> DerefMut for MoveList<E, N> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.moves[..self.top]
    }
}

impl<E: MoveEntry, const N: usize> MoveList<E, N> {
    pub fn unit(entry: E) -> Self {
        let mut moves = Self::empty();
        moves.push(entry);
        moves
    }

    pub fn push(&mut self, entry: E) {
        self.moves[self.top] = entry;
        self.top += 1;
    }

    pub fn retain(&mut self, keep: impl Fn(&E) -> bool) {
        let mut top = 0;
        for idx in 0 .. self.top {
            if keep(&self.moves[idx]) {
                self.moves[top] = self.moves[idx];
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

        for (idx, entry) in self.moves[0 .. self.top].iter().enumerate() {
            if entry.ordering_score() > best_score {
                best_score = entry.ordering_score();
                best_idx = idx;
            }
        }

        Some(best_idx)
    }
    
    pub fn consume_best(&mut self) -> Option<E> {
        let index = self.find_best_index()?;
        
        let entry = self.moves[index];
        
        self.consume_index(index);

        Some(entry)
    }
    
    pub fn consume_index(&mut self, index: usize) {
        self.top -= 1;
        self.moves.swap(index, self.top);
    }
}
