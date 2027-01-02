import argparse
import json
import time
from collections import deque
from contextlib import suppress
from dataclasses import dataclass
from datetime import datetime, timedelta
from html import escape
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import urlsplit

from rusty_renju_c import Color

from .arena import POS_RE, GameSnapshot, PairResult, Player

RECENT_PAIRS = 100
SAMPLE_WINDOW_SECONDS = 1800
RESULT = {Player.TARGET: "W", None: "D", Player.BASE: "L"}
POINTS = {Player.TARGET: 1.0, None: 0.5, Player.BASE: 0.0}


@dataclass
class Sample:
    timestamp: float
    pairs: int


def pair_count(report: dict) -> int:
    stats = report["stats"]
    return stats["pairs"] if stats else 0


class Run:
    def __init__(self, report: dict, now: float):
        self.first = now
        self.last = now
        self.report = report
        self.samples: deque[Sample] = deque()
        self.results: dict[int, dict] = {}

        self.record_pair(report)

    @property
    def finished(self) -> bool:
        return self.report["decision"] is not None

    @property
    def title(self) -> str:
        return self.report["title"] or self.report["id"][:8]

    @property
    def progress(self) -> str:
        return f'{pair_count(self.report)}/{self.report["max_openings"]}'

    def update(self, report: dict, now: float):
        self.last = now
        if not self.finished and pair_count(report) >= pair_count(self.report):
            self.report = report
            if self.finished:
                self.samples.clear()

        self.record_pair(report)

    def record_pair(self, report: dict):
        pair = report["pair_result"]
        if pair is None:
            return

        count = report["stats"]["pairs"]
        self.results[count] = pair
        if len(self.results) > RECENT_PAIRS:
            del self.results[min(self.results)]

        if self.finished or (self.samples and count <= self.samples[-1].pairs):
            return

        self.samples.append(Sample(self.last, count))
        while self.last - self.samples[0].timestamp > SAMPLE_WINDOW_SECONDS:
            self.samples.popleft()

    def throughput(self) -> tuple[str, str]:
        if len(self.samples) < 2:
            return "-", "-"

        first, last = self.samples[0], self.samples[-1]
        interval = (last.timestamp - first.timestamp) / (last.pairs - first.pairs)
        if interval <= 0:
            return "-", "-"

        pairs_left = self.report["max_openings"] - last.pairs
        remaining = timedelta(seconds=round(interval * pairs_left))
        return f"{60 / interval:.1f}", str(remaining)


def display(value, spec: str = "") -> str:
    if value is None or value == "":
        return "-"
    return escape(format(value, spec))


def series(values: list[int]) -> str:
    return " / ".join(map(str, values))


def timestamp(value: float) -> str:
    return datetime.fromtimestamp(value).strftime("%Y-%m-%d %H:%M:%S")


def llr_scale(stats: dict | None) -> str:
    value = stats.get("llr") if stats else None
    if value is None:
        return "-"

    lower, upper = stats["bounds"]
    left, right = 10, 170
    scale = (right - left) / (upper - lower)
    zero = left - lower * scale
    marker = min(right, max(left, zero + value * scale))
    label = min(right - 20, max(left + 20, marker))

    return f"""
        <svg width="180" height="42" fill="currentColor">
            <text x="{label}" y="15" text-anchor="middle">{value:+.2f}</text>
            <g transform="translate(0 20)">
                <path stroke="currentColor" d="M{left} 14H{right} M{left} 9v10 M{zero} 9v10 M{right} 9v10"/>
                <path d="M{marker} 10l-5 -8h10z"/>
            </g>
        </svg>
    """


def row(*cells) -> str:
    return "<tr>" + "".join(f"<td>{cell}</td>" for cell in cells) + "</tr>"


def table(headers, rows) -> str:
    head = "".join(f"<th>{header}</th>" for header in headers)
    header = f"<thead><tr>{head}</tr></thead>" if head else ""
    return f"""
        <div class="scroll">
            <table>
                {header}
                <tbody>{"".join(rows)}</tbody>
            </table>
        </div>
    """


def section(title: str, fields: dict) -> str:
    rows = (f"<tr><th>{name}</th><td>{value}</td></tr>" for name, value in fields.items())
    return f"<h2>{title}</h2>" + table((), rows)


def page(title: str, *content: str) -> str:
    return f"""
        <!doctype html>
        <html lang="en">
            <head>
                <meta charset="utf-8">
                <meta name="viewport" content="width=device-width, initial-scale=1">
                <title>{escape(title)}</title>
                <style>
                    body {{ max-width: 64rem; margin: 2rem auto; padding: 0 1rem; overflow-wrap: anywhere; }}
                    .scroll {{ overflow-x: auto; }}
                    table {{ width: 100%; min-width: 48rem; border-collapse: collapse; }}
                    th, td {{ border-bottom: 1px solid #ccc; padding: .4rem .8rem; text-align: left; }}
                    .runs :is(th, td) {{ padding-inline: .4rem; white-space: nowrap; }}
                    .runs :is(th, td):first-child {{ width: 1%; }}
                    .runs td:first-child a {{ display: block; max-width: 20ch; overflow: hidden; text-overflow: ellipsis; }}
                    .numeric :is(th, td):not(:first-child) {{ text-align: right; }}
                </style>
            </head>
            <body>
                {"".join(content)}
            </body>
        </html>
    """


def summary(run: Run) -> str:
    report = run.report
    title = f'<a href="/runs/{report["id"]}">{escape(run.title)}</a>'
    mode = report["mode"].upper()
    rate, remaining = run.throughput()
    status = escape(report["decision"]) if run.finished else remaining
    stats = report["stats"]
    if not stats:
        return row(title, mode, run.progress, "-", "-", "-", rate, status)

    rating = display(stats["elo"], "+.1f")
    half_width = stats["ci95-hw"]
    if half_width is not None:
        rating += f" ± {half_width:.1f}"

    return row(
        title,
        mode,
        run.progress,
        "/".join(map(str, stats["wdl"])),
        rating,
        llr_scale(stats),
        rate,
        status,
    )


def index(runs: dict[str, Run]) -> str:
    ordered = sorted(runs.values(), key=lambda run: (run.finished, -run.last))
    headers = ("Title", "Mode", "Pairs", "WDL", "ELO", "LLR", "P/min", "Status")
    runs_table = table(headers, map(summary, ordered))
    return page("Arena", f'<div class="runs">{runs_table}</div>')


def wdl_row(label: str, counts: list[int]) -> str:
    wins, draws, losses = counts
    score = (wins + draws / 2) / sum(counts)
    return row(label, wins, draws, losses, f"{score:.2%}")


def results(stats: dict | None) -> str:
    if not stats:
        return ""

    lower, upper = stats["ci95"]
    interval = "-" if lower is None or upper is None else f"{lower:+.1f} to {upper:+.1f}"

    fields = section("Results", {
        "Score": display(stats["score"], ".2%"),
        "ELO": display(stats["elo"], "+.1f"),
        "95% CI": interval,
        "CI Half-width": display(stats["ci95-hw"], ".1f"),
        "Pentanomial": series(stats["pen"]),
    })
    wdl = table(("Target", "Win", "Draw", "Loss", "Score"), [
        wdl_row("Total", stats["wdl"]),
        wdl_row("Black", stats["bwdl"]),
        wdl_row("White", stats["wwdl"]),
    ])
    return fields + f'<h2>WDL</h2><div class="numeric">{wdl}</div>'


def mode_settings(report: dict) -> str:
    if report["mode"] == "elo":
        return section("ELO", {
            "Min Openings": report["elo"]["min_openings"],
            "Max Openings": report["max_openings"],
        })

    sprt = report["sprt"]
    stats = report["stats"]
    lower, upper = stats["bounds"] if stats else (None, None)
    return section("SPRT", {
        "LLR": llr_scale(stats),
        "Elo0": sprt["elo0"],
        "Elo1": sprt["elo1"],
        "Alpha": sprt["alpha"],
        "Beta": sprt["beta"],
        "Lower Bound": display(lower, "+.2f"),
        "Upper Bound": display(upper, "+.2f"),
    })


def game_settings(report: dict) -> str:
    settings = report["settings"]
    game = section("Game", {
        "Rule": display(settings["rule"]),
        "Time Unit": display(settings["time_unit"]),
        "Draw In": settings["draw_in"],
        "CPUs per Pair": display(settings["cpus_per_pair"]),
    })

    sources = report["sources"]
    base, target = settings["base"], settings["target"]
    rows = [
        row("Source", display(sources["base"]), display(sources["target"])),
        row("Protocol", display(base["protocol"]), display(target["protocol"])),
        row("Params", display(base["params"]), display(target["params"])),
        row("Time", series(base["time"]), series(target["time"])),
    ]
    return game + "<h2>Engines</h2>" + table(("", "Base", "Target"), rows)


def game_link(game: GameSnapshot) -> str:
    count = len(POS_RE.findall(game.history))
    termination = escape(": ".join(game.termination))

    return f'<a href="https://renju.do1ph.in/?moves={game.history}" target="_blank" rel="noopener" title="{termination}">{RESULT[game.winner]} · {count}</a>'


def pair_row(number: int, pair: PairResult) -> str:
    black, white = pair.snapshots
    black_opener = Player.TARGET if pair.opening.opener_color == Color.BLACK else Player.BASE
    if black.opener != black_opener:
        black, white = white, black

    points = POINTS[black.winner] + POINTS[white.winner]
    return row(number, display(pair.opening.sequence), game_link(black), game_link(white), points)


def detail(run: Run) -> str:
    report = run.report
    rate, remaining = run.throughput()
    overview = section("Overview", {
        "UUID": display(report["id"]),
        "Mode": report["mode"].upper(),
        "Status": display(report["decision"] or "running"),
        "Pairs": run.progress,
        "First Report": timestamp(run.first),
        "Last Report": timestamp(run.last),
        "P/min": rate,
        "Remaining": remaining,
    })
    rows = (
        pair_row(number, PairResult.from_json(data))
        for number, data in sorted(run.results.items(), reverse=True)
    )
    pairs = table(("#", "Opening", "Target Black", "Target White", "Points"), rows)

    return page(
        run.title,
        '<a href="/">Arena</a>',
        f"<h1>{escape(run.title)}</h1>",
        overview,
        results(report["stats"]),
        mode_settings(report),
        game_settings(report),
        "<h2>Recent Pairs</h2>",
        pairs,
    )


class Monitor(HTTPServer):
    def __init__(self, address: tuple[str, int]):
        super().__init__(address, Handler)
        self.runs: dict[str, Run] = {}

    def receive(self, report: dict):
        run_id = report["id"]
        now = time.time()
        if run_id in self.runs:
            self.runs[run_id].update(report, now)
        else:
            self.runs[run_id] = Run(report, now)


class Handler(BaseHTTPRequestHandler):
    server: Monitor

    def do_GET(self):
        path = urlsplit(self.path).path
        if path == "/":
            html = index(self.server.runs)
        elif path.startswith("/runs/") and (run := self.server.runs.get(path[6:])):
            html = detail(run)
        else:
            self.send_error(404)
            return

        body = html.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        if urlsplit(self.path).path != "/report":
            self.send_error(404)
            return

        length = int(self.headers["Content-Length"])
        report = json.loads(self.rfile.read(length))
        self.server.receive(report)

        self.send_response(204)
        self.end_headers()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--address", default="127.0.0.1:8080", metavar="HOST:PORT")
    args = parser.parse_args()
    host, _, port = args.address.rpartition(":")

    with Monitor((host, int(port))) as server, suppress(KeyboardInterrupt):
        server.serve_forever()


if __name__ == "__main__":
    main()
