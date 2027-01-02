import json
import math
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from dataclasses import asdict
from http.client import HTTPConnection, HTTPSConnection
from pathlib import Path
from urllib.parse import urlsplit

from .arena import PairResult
from .binary_manager import Source
from .run import Run

_executor = ThreadPoolExecutor(max_workers=4)


def _json_value(value):
    if isinstance(value, dict):
        return {key: _json_value(item) for key, item in value.items()}
    if isinstance(value, tuple):
        return tuple(map(_json_value, value))
    if isinstance(value, float) and not math.isfinite(value):
        return None
    return value


def _post(address: str, body: bytes):
    url = urlsplit(address)
    connection = HTTPSConnection if url.scheme == "https" else HTTPConnection

    with closing(connection(url.netloc, timeout=3)) as client:
        client.request("POST", url.path.rstrip("/") + "/report", body, {"Content-Type": "application/json"})


def report(
    run: Run,
    settings: object,
    stats: dict | None = None,
    pair_result: PairResult | None = None,
    decision: str | None = None,
):
    if not run.monitor_urls:
        return

    sources = {
        player: source.key() if isinstance(source, Source) else Path(source).name
        for player, source in run.sources.items()
    }

    data = {
        "id": str(run.id),
        "title": run.monitor_title,
        "mode": run.mode,
        "max_openings": run.max_openings,
        "sources": sources,
        "settings": run.game.to_json(),
        run.mode: asdict(settings),
        "stats": stats,
        "pair_result": pair_result.to_json() if pair_result is not None else None,
        "decision": decision,
    }

    body = json.dumps(_json_value(data)).encode()

    for address in run.monitor_urls:
        _executor.submit(_post, address, body)
