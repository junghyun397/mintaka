import argparse
import json
from pathlib import Path

from rusty_renju_c import log

from . import binary_manager


def main():
    parser = argparse.ArgumentParser()

    binary_manager.add_build_arguments(parser)
    parser.add_argument("--manifest", type=Path, help="write engine paths and rule as JSON")

    args = parser.parse_args()

    log.configure("DEBUG")

    builds = binary_manager.parse_build_options(args)
    paths = {}
    for player, source in binary_manager.prepare_sources(builds).items():
        if isinstance(source, binary_manager.Source):
            path = binary_manager.build_binary(source, args.rule)
        else:
            path = source

        log.info(f"Arena {player} engine", {"path": path})
        paths[player] = path

    if args.manifest:
        manifest = {"rule": args.rule.name, "engines": {player: str(path) for player, path in paths.items()}}
        args.manifest.write_text(json.dumps(manifest))

    return paths


if __name__ == "__main__":
    main()
