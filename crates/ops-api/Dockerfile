# syntax=docker/dockerfile:1.7

FROM rust:1-bookworm AS builder
WORKDIR /workspace

COPY Cargo.toml ./Cargo.toml
COPY manifests/ ./manifests/
COPY crates/ops-api/Cargo.toml ./crates/ops-api/Cargo.toml
COPY crates/ops-api/src ./crates/ops-api/src
COPY crates/ops-api/migrations ./crates/ops-api/migrations
COPY crates/factory-manifest/Cargo.toml ./crates/factory-manifest/Cargo.toml
COPY crates/factory-manifest/src ./crates/factory-manifest/src
COPY crates/ops-agent/Cargo.toml ./crates/ops-agent/Cargo.toml
COPY crates/ops-agent/src ./crates/ops-agent/src
COPY crates/ops-deployer/Cargo.toml ./crates/ops-deployer/Cargo.toml
COPY crates/ops-deployer/src ./crates/ops-deployer/src

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/workspace/target \
    cargo build --release -p chetap-ops-api \
    && install -D /workspace/target/release/chetap-ops-api /out/chetap-ops-api

FROM debian:bookworm-slim AS runner
RUN groupadd --system --gid 10001 ops \
    && useradd --system --uid 10001 --gid ops --no-create-home ops

COPY --from=builder --chown=ops:ops /out/chetap-ops-api /usr/local/bin/chetap-ops-api

USER ops
ENV OPS_API_PORT=8080
ENV RUST_LOG=info
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/chetap-ops-api"]
