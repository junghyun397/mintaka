import math
import signal

from rusty_renju_c import log

from . import arena, worker_manager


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

    parser = arena.new_parser([30_000, 300, 0])

    parser.add_argument("--elo0", type=float, default=0.0)
    parser.add_argument("--elo1", type=float, default=10.0)
    parser.add_argument("--alpha", type=float, default=0.12)
    parser.add_argument("--beta", type=float, default=0.12)

    config = arena.Config.parse(parser)
    log.configure(config.args.log_level)
    openings = arena.load_openings(config)

    lower = math.log(config.args.beta) - math.log1p(-config.args.alpha)
    upper = math.log1p(-config.args.beta) - math.log(config.args.alpha)

    results = arena.GameResults()

    decision = "inconclusive"
    stats = {}

    bounds = f"[{lower:.3f}, {upper:.3f}]"
    log.info(f"SPRT Started [0, {config.args.max_openings}]", {
        "workers": sum(worker.count for worker in config.args.workers),
        "bounds": bounds,
        "elo": f"[{config.args.elo0:g}, {config.args.elo1:g}]",
    })

    with worker_manager.WorkerManager(config) as workers:
        for pair_result in workers.results(openings):
            results.add_pair(pair_result)
            llr = calculate_llr(results.pentanomial, config.args.elo0, config.args.elo1)

            stats = {
                **results.progress_stats(),
                "llr": f"{llr:.3f}",
            }

            log.info(f"Pair Finished [{results.pair_count}/{config.args.max_openings}]", stats)
            if config.args.jsonl_path is not None:
                log.jsonl(config.args.jsonl_path, pair_result.to_json())

            if llr <= lower:
                decision = "rejected"
                break
            if llr >= upper:
                decision = "accepted"
                break

    log.result({
        "decision": decision,
        "completed_openings": results.pair_count,
        "max_openings": config.args.max_openings,
        "elo": f"({config.args.elo0:g}, {config.args.elo1:g})",
        "bounds": bounds,
        **stats,
    })


if __name__ == "__main__":
    main()
