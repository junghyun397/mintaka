#[cfg(not(feature = "neural-eval"))]
mod heuristic_evaluator;
#[cfg(feature = "neural-eval")]
pub mod nnue;
mod pattern_encode;
pub mod pattern_ordering;

#[cfg(not(feature = "neural-eval"))]
pub use heuristic_evaluator::HeuristicEvaluator as Evaluator;
#[cfg(feature = "neural-eval")]
pub use nnue::neural_evaluator::NeuralEvaluator as Evaluator;
