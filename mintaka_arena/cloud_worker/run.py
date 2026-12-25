import argparse
import fcntl
import json
import os
import shlex
import signal
import subprocess
import sys
import tarfile
import time
import urllib.request
from contextlib import contextmanager
from pathlib import Path

from .. import worker_manager


DIRECTORY = Path(__file__).resolve().parent


def engine_arguments(archive: Path) -> list[str]:
    with tarfile.open(archive) as cache:
        try:
            manifest = json.load(cache.extractfile("engines.json"))
        except KeyError:
            raise ValueError("Rebuild the worker archive with cloud_worker.build_docker") from None

        engines = manifest["engines"]
        for path in engines.values():
            cache.getmember(path)

    return [
        "--rule", manifest["rule"],
        "--base-path", engines["base"],
        "--target-path", engines["target"],
    ]


def terraform(environment, *arguments, capture_output=False):
    environment["GOOGLE_OAUTH_ACCESS_TOKEN"] = subprocess.check_output(
        ["gcloud", "auth", "print-access-token"], text=True,
    ).strip()

    return subprocess.run(
        ["terraform", *arguments],
        cwd=DIRECTORY, check=True, env=environment, text=True,
        stdout=subprocess.PIPE if capture_output else None,
    ).stdout


@contextmanager
def cloud_workers(args):
    with urllib.request.urlopen("https://api.ipify.org", timeout=15) as response:
        controller_ip = response.read().decode().strip()

    variables = {
        "project": args.project,
        "region": args.region,
        "machine_type": args.machine_type,
        "instances": args.instances,
        "lifetime": args.lifetime,
        "name": "mintaka",
        "archive": args.cache.resolve(),
        "controller_ip": controller_ip,
    }
    environment = dict(os.environ, TF_IN_AUTOMATION="1", TF_INPUT="0")
    environment.update({f"TF_VAR_{name}": str(value) for name, value in variables.items()})

    state = DIRECTORY / ".terraform"
    state.mkdir(exist_ok=True)
    with (state / "workers.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise RuntimeError("Cloud workers are already managed by another process") from None

        terraform(environment, "init")
        try:
            with worker_manager.finish_on_interrupt():
                terraform(environment, "apply", "-auto-approve")

            addresses = terraform(environment, "output", "-json", "worker_addresses", capture_output=True)
            yield json.loads(addresses)
        finally:
            with worker_manager.finish_on_interrupt():
                terraform(environment, "destroy", "-auto-approve")


def main():
    parser = argparse.ArgumentParser(
        description="Share cloud workers until Ctrl+C or run one experiment with --suit.",
        allow_abbrev=False,
    )
    parser.add_argument("--project", required=True)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--region", default="us-central1")
    parser.add_argument("--machine-type", default="c4d-highcpu-8")
    parser.add_argument("--instances", type=int, required=True)
    parser.add_argument("--lifetime", type=int, default=7200, help="VM lifetime in seconds (default: 7200)")
    parser.add_argument("--suit", choices=["elo", "sprt"])
    parser.add_argument("params", nargs=argparse.REMAINDER)
    args = parser.parse_args()

    params = args.params[1:] if args.params[:1] == ["--"] else args.params
    if params and not args.suit:
        parser.error("experiment arguments require --suit")

    engines = engine_arguments(args.cache)
    signal.signal(signal.SIGTERM, signal.default_int_handler)

    with cloud_workers(args) as addresses:
        options = [*engines, "--workers", *addresses]
        if args.suit:
            subprocess.run([
                sys.executable, "-u", "-m", f"mintaka_arena.{args.suit}", *params, *options,
            ], check=True)
            return

        print("Pass these arguments to mintaka_arena.sprt or mintaka_arena.elo:")
        print(shlex.join(options), flush=True)
        print("Press Ctrl+C to destroy the shared workers.", flush=True)
        try:
            time.sleep(args.lifetime)
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
