# syntax=docker/dockerfile:1.29.0@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183

FROM debian:13.8-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS base

FROM base AS toolchain

RUN apt-get update && \
    apt-get install -y --no-install-recommends build-essential ca-certificates curl git && \
    rm -rf /var/lib/apt/lists/*

ENV MISE_AUTO_INSTALL="0"
ENV MISE_CACHE_DIR="/mise/cache"
ENV MISE_CONFIG_DIR="/mise"
ENV MISE_DATA_DIR="/mise"
ENV MISE_LOCKED="1"
ENV MISE_TRUSTED_CONFIG_PATHS="/app"
ENV PATH="/mise/shims:$PATH"

COPY --from=ghcr.io/jdx/mise:2026.12.14@sha256:68ceb7211167d149314203a33d18f004085412d61b0187b2923b564b43586ea7 /usr/local/bin/mise /usr/local/bin/mise

WORKDIR /app

COPY .config/mise.toml .config/mise.lock .config/
COPY --parents backend/mise.toml crates/mise.toml frontend/mise.toml ./

RUN --mount=type=cache,target=/mise/cache \
    mise install core:rust

FROM toolchain AS checker-builder

COPY crates/ crates/

RUN --mount=type=cache,target=/root/.cargo/registry \
    mise exec -- cargo build --locked --release --manifest-path crates/Cargo.toml \
    -p trakkin-provider-sdk --features testing --bin trakkin-provider-conformance

FROM base AS provider-checker

# Some providers load trust roots at startup, even when the check runs offline.
COPY --from=toolchain /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/
COPY --from=checker-builder /app/target/release/trakkin-provider-conformance /usr/local/bin/

WORKDIR /provider

ENTRYPOINT ["trakkin-provider-conformance"]

FROM toolchain AS builder

RUN --mount=type=cache,target=/mise/cache \
    mise install core:node aqua:pnpm/pnpm

COPY frontend/.npmrc frontend/package.json frontend/pnpm-lock.yaml frontend/pnpm-workspace.yaml frontend/

RUN --mount=type=cache,target=/pnpm/store \
    mise exec -- pnpm --dir frontend install --frozen-lockfile --store-dir /pnpm/store

COPY frontend/ frontend/

COPY crates/ crates/
COPY backend/Cargo.toml backend/Cargo.lock backend/build.rs backend/
COPY backend/migrations/ backend/migrations/
COPY backend/src/ backend/src/

RUN --mount=type=cache,target=/root/.cargo/git \
    --mount=type=cache,target=/root/.cargo/registry \
    --mount=type=cache,target=/app/target \
    mise run build && \
    install -D -m 755 target/release/trakkin /rootfs/usr/local/bin/trakkin

FROM base

ARG TRAKKIN_APP_UID=65532
ARG TRAKKIN_APP_GID=65532

RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates git libgcc-s1 util-linux && \
    rm -rf /var/lib/apt/lists/* && \
    groupadd --gid "${TRAKKIN_APP_GID}" trakkin && \
    useradd --uid "${TRAKKIN_APP_UID}" --gid "${TRAKKIN_APP_GID}" --home-dir /config --no-create-home --no-log-init --shell /usr/sbin/nologin trakkin && \
    install -d -o "${TRAKKIN_APP_UID}" -g "${TRAKKIN_APP_GID}" -m 0700 /config /run/trakkin/providers

COPY --from=builder /rootfs/ /
COPY LICENSE /usr/share/doc/trakkin/LICENSE

ENV HOME=/config
ENV LANG=C.UTF-8
ENV TRAKKIN_APP_BIND=0.0.0.0:8725
ENV TRAKKIN_APP_DATA_DIR=/config
ENV TRAKKIN_APP_PROVIDER_RUNTIME_DIR=/run/trakkin/providers

WORKDIR /config

USER ${TRAKKIN_APP_UID}:${TRAKKIN_APP_GID}

VOLUME ["/config"]

EXPOSE 8725

HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 CMD ["trakkin", "healthcheck"]

ENTRYPOINT ["trakkin"]
