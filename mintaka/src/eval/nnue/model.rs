use super::embedding::{FeatureSum, LocalFeature};
use super::intrinsics::dot;
use super::segment::{SEGMENT_SIZE, SegmentFeature, SegmentSum};
use rusty_renju::notation::color::{Color, ColorContainer};
use rusty_renju::notation::score::Score;
use std::simd::Simd;
use std::simd::num::SimdInt;

pub const EMBEDDING_SIZE: usize = 32;
const HIDDEN_SIZE: usize = 32;
const POLICY_HIDDEN_SIZE: usize = 16;

pub const ACTIVATION_MAX: i32 = 127;
const LOCAL_SCALE: i32 = 64;
const SUM_DIVISOR: i32 = 4;
const SEGMENT_DIVISOR: i32 = 4;
pub const WEIGHT_SCALE: i32 = 64;
const POLICY_SCALE: i32 = 32;

const HIDDEN_DIVISOR: i32 = SUM_DIVISOR * WEIGHT_SCALE * SEGMENT_DIVISOR;
const POLICY_DIVISOR: i32 = LOCAL_SCALE * WEIGHT_SCALE * SEGMENT_DIVISOR / POLICY_SCALE;
const VALUE_SCALE: i32 = LOCAL_SCALE * WEIGHT_SCALE;

pub type Context = [u8; HIDDEN_SIZE];
pub type PolicyBias = [i32; POLICY_HIDDEN_SIZE];

#[inline]
fn activate<const DIVISOR: i32>(sum: i32) -> i32 {
    ((sum + DIVISOR / 2) >> DIVISOR.ilog2()).clamp(0, ACTIVATION_MAX)
}

#[repr(C)]
pub struct Model {
    pub hidden: HiddenLayer,
    pub value: ValueHead,
    pub policy: PolicyHead,
}

#[repr(C)]
pub struct HiddenLayer {
    weights: [HiddenWeights; HIDDEN_SIZE],
    bias: ColorContainer<[i32; HIDDEN_SIZE]>,
}

#[repr(C)]
struct HiddenWeights {
    local: [i8; EMBEDDING_SIZE],
    segments: [i8; SEGMENT_SIZE],
}

impl HiddenLayer {
    pub fn forward(&self, global_sum: FeatureSum, segments: SegmentSum, player: Color) -> Context {
        let input = global_sum.cast::<i32>() * Simd::splat(SEGMENT_DIVISOR);

        std::array::from_fn(|i| {
            let weights = &self.weights[i];
            let local = input * Simd::from_array(weights.local).cast();
            let lines = segments * Simd::from_array(weights.segments).cast();
            let sum = (local + lines.resize(0)).reduce_sum();
            let bias = self.bias[player][i] * SEGMENT_DIVISOR;

            activate::<HIDDEN_DIVISOR>(sum + bias) as u8
        })
    }
}

#[repr(C)]
pub struct ValueHead {
    weights: [i8; HIDDEN_SIZE],
    bias: i32,
}

impl ValueHead {
    pub fn evaluate(&self, context: &Context, player: Color) -> Score {
        let raw = dot(context, &self.weights) + self.bias;
        let black_score = raw * 100 / VALUE_SCALE;
        let score = match player {
            Color::Black => black_score,
            Color::White => -black_score,
        };

        let limit = Score::MATE_MIN.value_i32() - 1;
        Score::from_i32(score.clamp(-limit, limit))
    }
}

#[repr(C)]
pub struct PolicyHead {
    hidden_weights: [PolicyWeights; POLICY_HIDDEN_SIZE],
    hidden_bias: [i32; POLICY_HIDDEN_SIZE],
    output_weights: [i8; POLICY_HIDDEN_SIZE],
}

#[repr(C)]
struct PolicyWeights {
    local: [i8; EMBEDDING_SIZE],
    segments: [i8; SEGMENT_SIZE],
    context: [i8; HIDDEN_SIZE],
}

impl PolicyHead {
    pub fn prepare_bias(&self, context: &Context) -> PolicyBias {
        std::array::from_fn(|i| {
            dot(context, &self.hidden_weights[i].context) + self.hidden_bias[i]
        })
    }

    pub fn score(&self, local: &LocalFeature, segments: SegmentFeature, bias: &PolicyBias) -> i16 {
        let mut score = 0;
        let input = segments.cast::<i32>();

        for (i, weights) in self.hidden_weights.iter().enumerate() {
            let lines = (input * Simd::from_array(weights.segments).cast()).reduce_sum();
            let sum = (bias[i] + dot(local.as_array(), &weights.local)) * SEGMENT_DIVISOR + lines;

            score += activate::<POLICY_DIVISOR>(sum) * i32::from(self.output_weights[i]);
        }

        (score / POLICY_SCALE) as i16
    }
}
