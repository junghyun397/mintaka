use super::accumulator::Accumulator;
use super::embedding::LocalFeature;
use super::loader;
use super::model::{Context, Model, PolicyBias, PolicyHead};
use super::segment::SegmentFeature;
use rusty_renju::board::{Board, MoveArtifact};
use rusty_renju::hash_key::HashKey;
use rusty_renju::notation::pos::{BOARD_SIZE, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::notation::score::Score;

#[derive(Clone)]
pub struct NeuralEvaluator<const R: RuleKind> {
    model: &'static Model,
    accumulator: Box<Accumulator>,
    head: Option<HashKey>,
    context: Context,
    policy_bias: Option<PolicyBias>,
    policy_segments: Box<[SegmentFeature; BOARD_SIZE]>,
}

pub struct PolicyView<'a> {
    head: &'static PolicyHead,
    features: &'a [LocalFeature; BOARD_SIZE],
    segments: &'a [SegmentFeature; BOARD_SIZE],
    bias: &'a PolicyBias,
}

impl<const R: RuleKind> Default for NeuralEvaluator<R> {
    fn default() -> Self {
        let (model, embedding) = loader::reference::<R>();

        Self {
            model,
            accumulator: Box::new(Accumulator::new(embedding)),
            head: None,
            context: Context::default(),
            policy_bias: None,
            policy_segments: Box::new([SegmentFeature::splat(0); BOARD_SIZE]),
        }
    }
}

impl<const R: RuleKind> NeuralEvaluator<R> {
    pub fn play(&mut self, pos: Pos, artifact: &MoveArtifact) {
        self.accumulator.play(pos, artifact.positions);
    }

    pub fn undo(&mut self, pos: Pos, artifact: &MoveArtifact) {
        self.accumulator.undo(pos, artifact.positions);
    }

    pub fn evaluate(&mut self, board: &Board<R>) -> Score {
        self.refresh(board);
        self.model.value.evaluate(&self.context, board.player)
    }

    pub fn policy(&mut self, board: &Board<R>) -> PolicyView<'_> {
        self.refresh(board);

        let head = &self.model.policy;
        let bias = self.policy_bias.get_or_insert_with(|| {
            self.accumulator.segments.gather(&mut self.policy_segments);
            head.prepare_bias(&self.context)
        });

        PolicyView {
            head,
            features: &self.accumulator.local_features,
            segments: &self.policy_segments,
            bias,
        }
    }

    fn refresh(&mut self, board: &Board<R>) {
        if self.head == Some(board.hash_key) {
            self.accumulator.clear_dirty();
            return;
        }

        self.accumulator.refresh(board);

        let segments = self.accumulator.segments.global_sum();
        self.context = self.model.hidden.forward(self.accumulator.global_sum, segments, board.player);
        self.policy_bias = None;
        self.head = Some(board.hash_key);
    }
}

impl PolicyView<'_> {
    #[inline]
    pub fn score(&self, pos: Pos) -> i16 {
        let idx = pos.idx_usize();

        self.head.score(&self.features[idx], self.segments[idx], self.bias)
    }
}
