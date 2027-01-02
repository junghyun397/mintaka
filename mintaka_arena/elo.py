import argparse
import signal
from contextlib import closing
from dataclasses import dataclass

from rusty_renju_c import log

from . import arena, monitor
from .run import Run, new_parser


@dataclass
class EloSettings:
    min_openings: int

    @classmethod
    def from_args(cls, args: argparse.Namespace) -> "EloSettings":
        return cls(args.min_openings)


def main():
    signal.signal(signal.SIGTERM, signal.default_int_handler)

    parser = new_parser([120000, 0, 5000])

    parser.add_argument("--min-openings", type=int, default=100)

    run, settings = Run.parse(parser, "elo", EloSettings.from_args, EloSettings)
    run.save(settings)

    results = arena.GameResults()

    decision = "complete"
    stats = {}

    log.info("ELO Started", {
        "min_openings": settings.min_openings,
        "max_openings": run.max_openings,
    })
    monitor.report(run, settings)

    with closing(run.results()) as pairs:
        for pair_result in pairs:
            results.add_pair(pair_result)
            stats = results.progress_stats()

            log.info(f"Pair Finished [{results.pair_count}/{run.max_openings}]", stats)
            monitor.report(run, settings, stats, pair_result)

            if results.pair_count >= settings.min_openings and stats["ci95-hw"] <= 2.0:
                decision = "precision"
                break

    log.result({
        "decision": decision,
        "completed_openings": results.pair_count,
        "max_openings": run.max_openings,
        **stats,
    })
    monitor.report(run, settings, stats, decision=decision)


if __name__ == "__main__":
    main()
