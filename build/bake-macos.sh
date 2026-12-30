#!/bin/bash
set -e

cd "$(dirname "$0")"
export PATH="$(dirname "$(rustup which cargo)"):$PATH"

target=aarch64-apple-darwin
dir="${CARGO_TARGET_DIR:-target}/$target/release"
mkdir -p artifacts/release

build_rule() {
    local rule=$1
    shift
    local piskvork="pbrain-mintaka_${rule}-15"
    local text_protocol="mintaka_text_protocol_${rule}"

    cargo build --locked --release --target "$target" -p mintaka_interface "$@" \
        --bin "$piskvork" --bin "$text_protocol"

    binaries+=("$dir/$piskvork" "$dir/$text_protocol")
}

build() {
    local binaries=()

    build_rule renju
    build_rule gomoku --no-default-features
    build_rule freestyle --no-default-features

    zip -qj "artifacts/release/mintaka-${VERSION:+$VERSION-}macos-aarch64-$1.zip" "${binaries[@]}"
}

RUSTFLAGS="-C target-feature=+neon,+dotprod,+fp16" build dotprod
RUSTFLAGS="-C target-feature=+neon,+dotprod,+fp16,+i8mm" build dotprod-i8mm
