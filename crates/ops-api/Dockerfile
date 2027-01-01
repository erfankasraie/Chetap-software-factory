# syntax=docker/dockerfile:1.7

FROM rust:1-bookworm AS builder
WORKDIR /workspace

COPY Cargo.toml ./Cargo.toml
COPY manifests/ ./manifests/

# Cargo loads every workspace member manifest even when building a single
# package with -p. Keep the Docker build context aligned with the root
# workspace so adding a new crate cannot make the Ops API image unbuildable.
# .dockerignore still removes generated targets and Node dependency trees.
COPY crates/ ./crates/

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
