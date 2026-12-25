FROM rust:bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends python3 git ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY rust-toolchain.toml .
RUN rustup toolchain install --profile minimal
COPY . .

ARG TARGET_CPU="znver5"
ARG RULE="Renju"
ARG BASE_REF=""
ARG TARGET_REF=""
ENV RUSTFLAGS="-C target-cpu=${TARGET_CPU}"

RUN cargo build --locked --release -p rusty_renju_c \
    && cp target/release/librusty_renju_c.so rusty_renju_c/

COPY --from=git_metadata / .git/

RUN python3 -B -m mintaka_arena.build --rule="$RULE" \
    --base-ref="$BASE_REF" --target-ref="$TARGET_REF" --manifest=engines.json

FROM scratch
COPY --from=builder /app/rusty_renju_c/*.py /app/rusty_renju_c/librusty_renju_c.so /rusty_renju_c/
COPY --from=builder /app/mintaka_arena /mintaka_arena
COPY --from=builder /app/artifacts/engines /artifacts/engines
COPY --from=builder /app/engines.json /engines.json
