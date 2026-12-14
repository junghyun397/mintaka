import argparse

from rusty_renju_c import RuleKind, log

from . import binary_manager


def main():
    parser = argparse.ArgumentParser()

    binary_manager.add_build_arguments(parser)

    args = parser.parse_args()

    log.configure("DEBUG")

    rule = RuleKind[args.rule.upper()]

    paths = {}
    for player, source in binary_manager.prepare_sources(args).items():
        if isinstance(source, binary_manager.Source):
            path = binary_manager.build_binary(source, rule=rule)
        else:
            path = source

        log.info(f"Arena {player} engine", {"path": path})
        paths[player] = path

    return paths


if __name__ == "__main__":
    main()
