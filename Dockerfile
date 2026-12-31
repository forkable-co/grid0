# syntax=docker/dockerfile:1
# grid0 — self-contained server image.
# Multi-stage: build the SPA, then compile the server, then ship a slim runtime
# with the binary + the built SPA. The server serves the SPA from WEB_DIST at
# runtime (it is not embedded).
#
# The SPA bundles grid0's client-side engine (crates/grid0-wasm compiled to wasm),
# so the web stage needs the Rust+wasm toolchain for `pnpm build` (its build:wasm
# step) and the whole repo in context — the wasm crate resolves against the root
# workspace and gen:api:check reads ../openapi.json. Mirrors word0's web stage.

# --- Stage 1: build the web SPA (needs the Rust+wasm toolchain for build:wasm) ---
FROM rust:1-bookworm AS web
WORKDIR /src
ENV PNPM_HOME=/pnpm PATH=/pnpm:$PATH
RUN rustup target add wasm32-unknown-unknown \
 && cargo install wasm-bindgen-cli --version 0.2.127 --locked \
 && apt-get update \
 && apt-get install -y --no-install-recommends curl git \
 && curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
 && apt-get install -y --no-install-recommends nodejs \
 && rm -rf /var/lib/apt/lists/* \
 && corepack enable && corepack prepare pnpm@10 --activate
# Whole context: build:wasm compiles crates/grid0-wasm (resolved against the root
# workspace) and gen:api:check reads ../openapi.json. .dockerignore keeps target/,
# node_modules/, dist/ and web/src/wasm/ out.
COPY . .
WORKDIR /src/web
# Embed the shared 0-i18n catalogs at the pinned rev (.0-i18n-ref). Without a
# 0-i18n checkout the SPA builds English-only; I18N_STRICT makes that a hard
# error so a release image can never silently ship without translations.
RUN git clone --quiet https://github.com/forkable-co/0-i18n /0-i18n \
 && git -C /0-i18n checkout --quiet "$(cat .0-i18n-ref)"
ENV ZERO_I18N_DIR=/0-i18n I18N_STRICT=1
RUN pnpm install --frozen-lockfile && pnpm build

# --- Stage 2: build the server ---------------------------------------------------
FROM rust:1-bookworm AS build
WORKDIR /src
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential pkg-config \
 && rm -rf /var/lib/apt/lists/*
COPY . .
RUN cargo build --release -p grid0-server

# --- Stage 3: runtime ------------------------------------------------------------
FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 grid0
COPY --from=build /src/target/release/grid0-server /usr/local/bin/grid0-server
COPY --from=web   /src/web/dist /app/web/dist
USER grid0
EXPOSE 8099
# DATABASE_URL has no default (a secret; naming.md §8) — provide it at runtime,
# pointed at the NOSUPERUSER app role so RLS is enforced.
ENV BIND_ADDR=0.0.0.0:8099 \
    WEB_DIST=/app/web/dist \
    MAX_CONNECTIONS=10
ENTRYPOINT ["grid0-server"]
