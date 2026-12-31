use crate::board::{Board, DeltaCache, IncrementalUpdate, PatternSnapshot};
use crate::board_io::{BoardData, BoardDeserializeError};
use crate::history::{History, HistoryError};
use crate::notation::pos::Pos;
use crate::notation::rule::RuleKind;
use crate::utils::empty::Empty;
#[cfg(feature = "typeshare")]
use typeshare::typeshare;
use crate::notation::color::ColorContainer;
use crate::notation::pos;

#[cfg_attr(feature = "typeshare", typeshare(serialized_as = "GameStateData"))]
#[cfg_attr(feature = "serde", derive(serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "GameStateData"))]
#[derive(Copy, Clone)]
pub struct GameState<const R: RuleKind> {
    pub board: Board<R>,
    pub history: History,
}

impl<const R: RuleKind> Empty for GameState<R> {
    fn empty() -> Self {
        Self {
            board: Board::empty(),
            history: History::empty(),
        }
    }
}

impl<const R: RuleKind> GameState<R> {
    pub fn play(mut self, pos: Pos) -> Self {
        let _: () = self.play_mut(pos);
        self
    }

    pub fn pass(mut self) -> Self {
        self.pass_mut();
        self
    }

    pub fn undo(mut self) -> Self {
        let _: () = self.undo_mut();
        self
    }

    pub fn play_mut<U: IncrementalUpdate>(&mut self, pos: Pos) -> U {
        self.history.set_mut(pos);
        self.board.set_mut(pos)
    }

    pub fn pass_mut(&mut self) {
        self.history.pass_mut();
        self.board.pass_mut();
    }

    pub fn undo_mut<U: IncrementalUpdate>(&mut self) -> U {
        match self.pop_move() {
            Some(pos) => self.board.unset_mut(pos),
            None => U::EMPTY,
        }
    }

    pub fn restore_mut(&mut self, cache: &DeltaCache, snapshot: &PatternSnapshot) {
        if let Some(pos) = self.pop_move() {
            self.board.restore_mut(pos, cache, snapshot);
        }
    }

    fn pop_move(&mut self) -> Option<Pos> {
        let pos = self.history.pop_mut()?.ok();
        if pos.is_none() {
            self.board.unpass_mut();
        }

        pos
    }

    pub fn len(&self) -> usize {
        self.history.len()
    }

    pub fn is_empty(&self) -> bool {
        self.board.hot_field.is_empty()
    }

    pub fn build_from_board(board: Board<R>) -> Result<Self, HistoryError> {
        let mut history = History::EMPTY;
        let mut next = ColorContainer::new(0, 1);

        let rings = (1 ..= pos::CENTER_ROW_COL).flat_map(|radius| {
            let start = pos::CENTER_ROW_COL - radius;
            let end = pos::CENTER_ROW_COL + radius;

            [start, end].into_iter()
                .flat_map(move |row| (start ..= end).map(move |col| Pos::from_cartesian(row, col)))
                .chain(
                    [start, end].into_iter()
                        .flat_map(move |col| (start + 1 .. end).map(move |row| Pos::from_cartesian(row, col)))
                )
        });

        for pos in std::iter::once(pos::CENTER).chain(rings) {
            let Some(color) = board.stone_kind(pos) else {
                continue;
            };

            let idx = next[color];
            *history.entries.get_mut(idx).ok_or(HistoryError::HistoryTooLong)? = pos.into();
            history.top = history.top.max(idx + 1);
            next[color] += 2;
        }

        if history.player() != board.player {
            if history.is_full() {
                return Err(HistoryError::HistoryTooLong);
            }

            history.pass_mut();
        }

        Ok(Self { board, history })
    }
}

impl<const R: RuleKind> TryFrom<Board<R>> for GameState<R> {
    type Error = HistoryError;

    fn try_from(board: Board<R>) -> Result<Self, Self::Error> {
        Self::build_from_board(board)
    }
}

impl<const R: RuleKind> From<History> for GameState<R> {
    fn from(history: History) -> Self {
        let board = (&history).into();

        Self { board, history }
    }
}

#[cfg_attr(feature = "typeshare", typeshare)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Copy, Clone)]
pub struct GameStateData {
    pub board_data: BoardData,
    pub history: History,
}

impl<const R: RuleKind> From<&GameState<R>> for GameStateData {
    fn from(state: &GameState<R>) -> Self {
        Self { board_data: (&state.board).into(), history: state.history }
    }
}

impl<const R: RuleKind> TryFrom<GameStateData> for GameState<R> {
    type Error = BoardDeserializeError;

    fn try_from(data: GameStateData) -> Result<Self, Self::Error> {
        Ok(Self {
            board: data.board_data.try_into()?,
            history: data.history,
        })
    }
}

#[cfg(feature = "serde")]
impl<const R: RuleKind> serde::Serialize for GameState<R> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: serde::Serializer {
        GameStateData::from(self).serialize(serializer)
    }
}
