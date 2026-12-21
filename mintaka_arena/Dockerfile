FROM rust:bookworm

RUN apt-get update && apt-get install -y --no-install-recommends git openssh-client python3 ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app/mintaka

RUN git config --global --add safe.directory /app/mintaka

COPY . .

RUN rustup toolchain install --profile minimal

RUN cargo build --locked --release -p rusty_renju_c \
    && cp target/release/librusty_renju_c.so rusty_renju_c/

COPY --from=git_metadata / .git/

ENTRYPOINT ["bash", "/app/mintaka/mintaka_arena/docker.sh"]
