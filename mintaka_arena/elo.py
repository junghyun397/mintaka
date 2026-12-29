import argparse
import math
import signal
from contextlib import closing
from dataclasses import dataclass

from rusty_renju_c import log

from . import arena
from .run import Run, new_parser


@dataclass
class EloSettings:
    min_openings: int
    base_elo: float

    @classmethod
    def from_args(cls, args: argparse.Namespace) -> "EloSettings":
        return cls(args.min_openings, args.base_elo)


def calculate_elo(score: float) -> float:
    if score == 0.0:
        return -math.inf
    if score == 1.0:
        return math.inf
    return 400.0 * math.log10(score / (1.0 - score))


def calculate_ci95(score: float, squared_errors: float, count: int) -> tuple[float, float]:
    variance = max(squared_errors, 1.0)
    loglog = math.log(math.log(2.0 * variance))
    radius = (1.7 * math.sqrt(variance * (loglog + 3.8)) + 3.4 * loglog + 13.0) / count
    return calculate_elo(max(0.0, score - radius)), calculate_elo(min(1.0, score + radius))


def main():
    signal.signal(signal.SIGTERM, signal.default_int_handler)

    parser = new_parser([120000, 0, 5000])

    parser.add_argument("--min-openings", type=int, default=100)
    parser.add_argument("--base-elo", type=float, default=1000.0)

    run, settings = Run.parse(parser, "elo", EloSettings.from_args, EloSettings)
    run.save(settings)

    results = arena.GameResults()
    score = results.score
    squared_errors = 0.0

    decision = "complete"
    stats = {}

    log.info(f"ELO Started [{settings.min_openings}, {run.max_openings}]", {
        "base": settings.base_elo,
    })

    with closing(run.results()) as pairs:
        for pair_result in pairs:
            pair_score = results.add_pair(pair_result)
            squared_errors += (pair_score / 2.0 - score) ** 2

            score = results.score
            elo_delta = calculate_elo(score)
            target_elo = settings.base_elo + elo_delta

            lower, upper = calculate_ci95(score, squared_errors, results.pair_count)
            half_width = (upper - lower) / 2.0

            stats = {
                **results.progress_stats(),
                "delta": f"{elo_delta:+.2f}",
                "elo": f"{settings.base_elo:.2f}-{target_elo:.2f}",
                "ci95": f"[{lower:+.2f}, {upper:+.2f}]",
                "ci95-hw": f"{half_width:.2f}",
            }

            log.info(f"Pair Finished [{results.pair_count}/{run.max_openings}]", stats)

            if results.pair_count >= settings.min_openings and half_width <= 2.0:
                decision = "precision"
                break

    log.result({
        "decision": decision,
        "completed_openings": results.pair_count,
        "max_openings": run.max_openings,
        **stats,
    })


if __name__ == "__main__":
    main()
