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
    cargo build --release -p chetap-ops-agent \
    && install -D /workspace/target/release/chetap-ops-agent /out/chetap-ops-agent

FROM debian:bookworm-slim AS runner
RUN groupadd --system --gid 10001 ops \
    && useradd --system --uid 10001 --gid ops --create-home ops \
    && install -d -o ops -g ops -m 0700 /var/lib/chetap-ops-agent

COPY --from=builder --chown=ops:ops /out/chetap-ops-agent /usr/local/bin/chetap-ops-agent

USER ops
ENV OPS_AGENT_STATE_DIR=/var/lib/chetap-ops-agent
ENTRYPOINT ["/usr/local/bin/chetap-ops-agent"]
