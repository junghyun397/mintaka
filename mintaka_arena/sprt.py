import argparse
import math
import signal
from contextlib import closing
from dataclasses import dataclass

from rusty_renju_c import log

from . import arena, monitor
from .run import Run, new_parser


@dataclass
class SprtSettings:
    elo0: float
    elo1: float
    alpha: float
    beta: float

    @classmethod
    def from_args(cls, args: argparse.Namespace) -> "SprtSettings":
        return cls(args.elo0, args.elo1, args.alpha, args.beta)


def score_from_elo(elo: float) -> float:
    odds = 10.0 ** (-abs(elo) / 400.0)
    return 1.0 / (1.0 + odds) if elo >= 0 else odds / (1.0 + odds)


def fit_probabilities(counts: list[float], score: float) -> list[float]:
    offsets = [i / 4.0 - score for i in range(5)]
    lower = -1.0 / offsets[-1]
    upper = -1.0 / offsets[0]

    midpoint = 0
    for _ in range(64):
        midpoint = (lower + upper) / 2.0
        if midpoint == lower or midpoint == upper:
            break

        slope = sum(count * offset / (1.0 + midpoint * offset) for count, offset in zip(counts, offsets))
        if slope > 0:
            lower = midpoint
        else:
            upper = midpoint

    total = sum(counts)
    return [count / total / (1.0 + midpoint * offset) for count, offset in zip(counts, offsets)]


def calculate_llr(pentanomial: list[int], elo0: float, elo1: float) -> float:
    if sum(pentanomial) == 0:
        return 0.0

    counts = [count if count else 1e-3 for count in pentanomial]
    probabilities0 = fit_probabilities(counts, score_from_elo(elo0))
    probabilities1 = fit_probabilities(counts, score_from_elo(elo1))
    return sum(count * math.log(p1 / p0) for count, p0, p1 in zip(counts, probabilities0, probabilities1))


def main():
    signal.signal(signal.SIGTERM, signal.default_int_handler)

    parser = new_parser([30_000, 300, 0])

    parser.add_argument("--elo0", type=float, default=0.0)
    parser.add_argument("--elo1", type=float, default=10.0)
    parser.add_argument("--alpha", type=float, default=0.12)
    parser.add_argument("--beta", type=float, default=0.12)

    run, settings = Run.parse(parser, "sprt", SprtSettings.from_args, SprtSettings)
    run.save(settings)

    lower = math.log(settings.beta) - math.log1p(-settings.alpha)
    upper = math.log1p(-settings.beta) - math.log(settings.alpha)

    results = arena.GameResults()

    decision = "inconclusive"
    stats = {}

    bounds = (lower, upper)
    hypotheses = (settings.elo0, settings.elo1)

    log.info(f"SPRT Started", {
        "max-openings": run.max_openings,
        "elo-hypotheses": hypotheses,
        "bounds": bounds,
    })
    monitor.report(run, settings)

    with closing(run.results()) as pairs:
        for pair_result in pairs:
            results.add_pair(pair_result)
            llr = calculate_llr(results.pentanomial, settings.elo0, settings.elo1)

            stats = {
                **results.progress_stats(),
                "llr": llr,
                "bounds": bounds,
            }

            log.info(f"Pair Finished [{results.pair_count}/{run.max_openings}]", stats)
            monitor.report(run, settings, stats, pair_result)

            if llr <= lower:
                decision = "rejected"
                break
            if llr >= upper:
                decision = "accepted"
                break

    log.result({
        "decision": decision,
        "completed_openings": results.pair_count,
        "max_openings": run.max_openings,
        "elo-hypotheses": hypotheses,
        **stats,
    })
    monitor.report(run, settings, stats, decision=decision)


if __name__ == "__main__":
    main()
