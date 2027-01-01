# syntax=docker/dockerfile:1.7

FROM rust:1-bookworm AS builder
WORKDIR /workspace

COPY Cargo.toml ./Cargo.toml
COPY manifests/ ./manifests/

# Cargo loads all root workspace members even when a single -p package is
# built. Keep this image context aligned with the root workspace definition.
# The root .dockerignore excludes generated targets and Node dependency trees.
COPY crates/ ./crates/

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
