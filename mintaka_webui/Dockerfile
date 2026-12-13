FROM node:24-bookworm-slim AS node

FROM rust:bookworm AS webui-builder

COPY --from=node /usr/local/ /usr/local/

RUN npm install --global corepack && corepack enable

WORKDIR /app

COPY . .

RUN rustup toolchain install --profile minimal

RUN pnpm install --frozen-lockfile

# cached build
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    pnpm run requirements

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/app/target \
    pnpm build

FROM server AS runtime

COPY --from=webui-builder /app/mintaka_webui/app/dist mintaka_webui/app/dist

ENV WEBUI=true
