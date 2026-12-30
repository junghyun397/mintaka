FROM rust:trixie AS builder

WORKDIR /app
COPY rust-toolchain.toml .
RUN rustup toolchain install --profile minimal

ARG RUST_TARGET
RUN <<'EOF'
set -e
rustup target add "$RUST_TARGET"
host=$(rustc -vV | sed -n 's/^host: //p')
packages=zip

case "$RUST_TARGET" in
    "$host") ;;
    x86_64-pc-windows-gnu) packages="$packages gcc-mingw-w64-x86-64-posix" ;;
    x86_64-unknown-linux-gnu) packages="$packages gcc-x86-64-linux-gnu libc6-dev-amd64-cross" ;;
    aarch64-unknown-linux-gnu) packages="$packages gcc-aarch64-linux-gnu libc6-dev-arm64-cross" ;;
esac

apt-get update
apt-get install -y --no-install-recommends $packages
rm -rf /var/lib/apt/lists/*
EOF

ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc \
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc

COPY . .

ARG RUSTFLAGS
ARG ARTIFACT
RUN <<'EOF'
set -e
mkdir /output
dir="target/$RUST_TARGET/release"
case "$RUST_TARGET" in
    *-windows-*) ext=.exe ;;
    *) ext= ;;
esac

build_rule() {
    rule=$1
    shift
    piskvork="pbrain-mintaka_${rule}-15"
    text_protocol="mintaka_text_protocol_${rule}"

    cargo build --locked --release --target "$RUST_TARGET" -p mintaka_interface "$@" \
        --bin "$piskvork" --bin "$text_protocol"

    zip -qj "/output/$ARTIFACT.zip" "$dir/$piskvork$ext" "$dir/$text_protocol$ext"
}

build_rule renju
build_rule gomoku --no-default-features
build_rule freestyle --no-default-features
EOF

FROM scratch
COPY --from=builder /output/ /
