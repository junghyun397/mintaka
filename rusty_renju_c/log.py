import json
import logging
import time
from functools import partial
from pathlib import Path


class UTCFormatter(logging.Formatter):
    converter = time.gmtime
    default_time_format = "%Y-%m-%dT%H:%M:%S"
    default_msec_format = "%s.%03dZ"


def configure(level=logging.INFO):
    handler = logging.StreamHandler()
    handler.setFormatter(UTCFormatter("%(asctime)s %(levelname)s %(message)s"))
    logging.basicConfig(level=level, handlers=[handler], force=True)


def _fields(data: dict, prefix=""):
    for name, value in data.items():
        key = f"{prefix}{name}"
        if isinstance(value, dict):
            yield from _fields(value, f"{key}.")
        elif value is None:
            yield f"{key}=n/a"
        elif isinstance(value, float):
            yield f"{key}={value:.6g}"
        else:
            yield f"{key}={value}"


def _log(level, event: str, data: dict, *, exc_info=False):
    if logging.getLogger().isEnabledFor(level):
        logging.log(level, "%s: %s", event, ", ".join(_fields(data)), exc_info=exc_info)


debug = partial(_log, logging.DEBUG)
info = partial(_log, logging.INFO)
warning = partial(_log, logging.WARNING)
error = partial(_log, logging.ERROR)
exception = partial(error, exc_info=True)


def result(data: dict):
    print(", ".join(_fields(data)), flush=True)


def jsonl(path: str, data: dict):
    output = Path(path)
    with output.open("a", encoding="utf-8") as stream:
        print(json.dumps(data, ensure_ascii=False, allow_nan=False), file=stream)
