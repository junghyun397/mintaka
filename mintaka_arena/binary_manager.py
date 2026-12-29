import argparse
import base64
import fcntl
import hashlib
import shutil
import subprocess
import sys
import tempfile
from contextlib import contextmanager
from dataclasses import asdict, dataclass
from pathlib import Path

from rusty_renju_c import RuleKind, log
from . import arena


@contextmanager
def build_lock():
    path = Path("artifacts/arena.lock")
    path.parent.mkdir(parents=True, exist_ok=True)

    with path.open("a+b") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        try:
            yield
        finally:
            fcntl.flock(lock, fcntl.LOCK_UN)


def add_build_arguments(parser: argparse.ArgumentParser):
    parser.add_argument("--rule", type=RuleKind.parse, choices=list(RuleKind), default=RuleKind.RENJU)
    parser.add_argument("--bin-lib", default=".")

    for player in arena.Player:
        ref_group = parser.add_mutually_exclusive_group()
        ref_group.add_argument(f"--{player}-path", help="engine binary path relative to --bin-lib")
        ref_group.add_argument(f"--{player}-ref", type=str, help="REMOTE/BRANCH[@COMMIT] (default: origin/master)")

        parser.add_argument(f"--{player}-patch", type=str, help="exact patch file path")
        parser.add_argument(f"--{player}-features", default="", help="comma-separated Cargo features")


def git(*args, cwd=None, input=None) -> bytes:
    return subprocess.check_output(["git", *args], cwd=cwd, input=input, stderr=subprocess.PIPE)


def resolve_commit(ref: str) -> str:
    return git("rev-parse", "--verify", "--end-of-options", f"{ref}^{{commit}}").decode().strip()


def parse_ref(value: str) -> tuple[str, str | None]:
    ref, separator, commit = value.partition("@")
    if "/" not in ref or (separator and not commit):
        raise ValueError(f"Expected REMOTE/BRANCH[@COMMIT], got: {value}")
    return ref, commit or None


def fetch(refs):
    for ref in dict.fromkeys(refs):
        remote, separator, branch = ref.partition("/")
        if not remote or not separator or not branch:
            raise ValueError(f"Expected REMOTE/BRANCH, got: {ref}")

        git("check-ref-format", f"refs/heads/{branch}")
        git("check-ref-format", f"refs/remotes/{ref}")
        git("fetch", "--", remote, f"+refs/heads/{branch}:refs/remotes/{ref}")


@dataclass
class Source:
    ref: str
    commit: str
    patch: bytes | None = None
    features: tuple[str, ...] = ()

    def key(self) -> str:
        ref = self.ref.replace("/", "-")
        key = f"{ref}-{self.commit}"

        if self.features:
            key += "-features-" + hashlib.sha256(",".join(self.features).encode()).hexdigest()[:16]

        if self.patch:
            return f"{key}-{hashlib.sha256(self.patch).hexdigest()}"
        else:
            return key

    def cache_path(self, rule: RuleKind) -> Path:
        return Path("artifacts/engines") / f"mintaka_text_protocol_{rule}-{self.key()}"

    def to_json(self):
        return asdict(self) | {
            "patch": base64.b64encode(self.patch).decode("ascii") if self.patch else None,
        }

    @classmethod
    def from_json(cls, data):
        patch = base64.b64decode(data["patch"]) if data["patch"] else None
        return cls(data["ref"], data["commit"], patch, tuple(data["features"]))


type Sources = dict[arena.Player, Source | str]


def sources_to_json(sources: Sources):
    return {
        player: source.to_json() if isinstance(source, Source) else source
        for player, source in sources.items()
    }


def sources_from_json(data) -> Sources:
    return {
        arena.Player(name): Source.from_json(source) if isinstance(source, dict) else source
        for name, source in data.items()
    }


@dataclass
class BuildOptions:
    path: str | None
    ref: str | None
    patch: str | None
    features: str


def parse_build_options(args: argparse.Namespace) -> dict[arena.Player, BuildOptions]:
    return {
        arena.Player.BASE: BuildOptions(args.base_path, args.base_ref, args.base_patch, args.base_features),
        arena.Player.TARGET: BuildOptions(args.target_path, args.target_ref, args.target_patch, args.target_features),
    }


@build_lock()
def prepare_sources(options: dict[arena.Player, BuildOptions]) -> Sources:
    refs = {
        player: parse_ref(build.ref or "origin/master")
        for player, build in options.items()
        if not build.path
    }
    fetch(ref for ref, _ in refs.values())

    sources: Sources = {}
    for player, build in options.items():
        if build.path:
            sources[player] = build.path
            continue

        ref, commit = refs[player]
        commit = resolve_commit(commit or f"refs/remotes/{ref}")
        git("merge-base", "--is-ancestor", commit, f"refs/remotes/{ref}")
        patch_data = Path(build.patch).read_bytes() if build.patch else None
        features = tuple(sorted(set(filter(None, (
            value.strip() for value in build.features.split(",")
        )))))
        sources[player] = Source(ref, commit, patch_data or None, features)

    return sources


@build_lock()
def build_binary(source: Source, rule: RuleKind) -> Path:
    key = source.key()

    binary_name = f"mintaka_text_protocol_{rule}"
    cached = source.cache_path(rule)
    if cached.is_file():
        log.info("Arena cache hit", {"path": cached})
        return cached

    log.info("Arena building", {"key": key})
    fetch([source.ref])
    cached.parent.mkdir(parents=True, exist_ok=True)
    target = Path("target/arena").absolute()
    with tempfile.TemporaryDirectory(dir=cached.parent) as directory:
        worktree = Path(directory) / "source"
        git("worktree", "add", "--detach", str(worktree), source.commit)
        try:
            if source.patch:
                git("apply", "--binary", "--whitespace=nowarn", "-", cwd=worktree, input=source.patch)
            subprocess.run(
                ["cargo", "build", "--release", "-p", "mintaka_interface",
                 "--bin", binary_name, "--target-dir", str(target)]
                + (["--features", ",".join(source.features)] if source.features else []),
                cwd=worktree, check=True, stdout=sys.stderr,
            )
            staged = Path(directory) / binary_name
            shutil.copy2(target / "release" / binary_name, staged)
            staged.replace(cached)
        finally:
            git("worktree", "remove", "--force", str(worktree))
    return cached


def prepare_engines(sources: Sources, rule: RuleKind, bin_lib: str) -> dict[str, str]:
    root = Path(bin_lib).resolve()
    return {
        f"{player}_path": str(build_binary(source, rule) if isinstance(source, Source) else root / source)
        for player, source in sources.items()
    }
