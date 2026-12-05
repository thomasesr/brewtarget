# Brewtarget, as one container: a Dioxus browser build and the axum server that serves it.
#
# Build context is the repository root, because the server reads `data/` and the Rust build
# includes files from `schema/`.  The final image is distroless: no shell, no package manager,
# no writable path except the `/data` volume.

# Bookworm on purpose: the runtime is distroless cc-debian12, and a binary built against a newer
# glibc than the runtime has is a link error nobody sees until the container starts.
ARG RUST_IMAGE=rust:slim-bookworm
ARG DIOXUS_VERSION=0.7.10

# ---------------------------------------------------------------------------------------------
# The browser interface.
# ---------------------------------------------------------------------------------------------
FROM ${RUST_IMAGE} AS web

ARG DIOXUS_VERSION
# The About screen's build identity.  `.git` is not in the build context, so these are either
# passed by the caller or replaced below with a digest of the sources.
ARG BT_BUILD_COMMIT=
ARG BT_BUILD_DIRTY=

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      binaryen \
      build-essential \
      ca-certificates \
      libssl-dev \
      pkg-config \
 && rm -rf /var/lib/apt/lists/*

# The CLI is installed before the source is copied so a source-only change does not rebuild it.
RUN rustup target add wasm32-unknown-unknown \
 && cargo install dioxus-cli --version "${DIOXUS_VERSION}" --locked

WORKDIR /app
COPY rust/Cargo.toml rust/Cargo.lock rust/rust-toolchain.toml rust/rustfmt.toml rust/clippy.toml ./
COPY rust/crates ./crates
COPY schema /schema
# No `.git` here, so a commit cannot be read.  Use what the caller passed, or a digest of the
# sources: a build id that is stable for the same source and changes with it.
RUN commit="${BT_BUILD_COMMIT:-}"; \
    if [ -z "$commit" ]; then \
      commit="$(find Cargo.toml Cargo.lock crates /schema -type f -exec sha256sum {} + \
        | awk '{print $1}' | sort | sha256sum | cut -c1-12)"; \
    fi; \
    BT_BUILD_COMMIT="$commit" BT_BUILD_DIRTY="${BT_BUILD_DIRTY:-unknown}" \
      dx build --package bt-web --release

# ---------------------------------------------------------------------------------------------
# The server.
# ---------------------------------------------------------------------------------------------
FROM ${RUST_IMAGE} AS backend

ARG BT_BUILD_COMMIT=
ARG BT_BUILD_DIRTY=

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      build-essential \
      ca-certificates \
      pkg-config \
 && rm -rf /var/lib/apt/lists/*

# Keep the repository's layout: crates read schema files through `../../../schema`.
WORKDIR /app
COPY rust/Cargo.toml rust/Cargo.lock rust/rust-toolchain.toml rust/rustfmt.toml rust/clippy.toml ./rust/
COPY rust/crates ./rust/crates
COPY schema ./schema
WORKDIR /app/rust
RUN commit="${BT_BUILD_COMMIT:-}"; \
    if [ -z "$commit" ]; then \
      commit="$(find Cargo.toml Cargo.lock crates ../schema -type f -exec sha256sum {} + \
        | awk '{print $1}' | sort | sha256sum | cut -c1-12)"; \
    fi; \
    BT_BUILD_COMMIT="$commit" BT_BUILD_DIRTY="${BT_BUILD_DIRTY:-unknown}" \
      cargo build --release --locked -p bt-server --target-dir /app/target

# A directory with the volume's ownership, so a fresh named volume is writable by the non-root
# user.  Docker copies ownership from the image path when it first creates the volume.
RUN mkdir -p /app/state && chown 65532:65532 /app/state

# ---------------------------------------------------------------------------------------------
# The image.
# ---------------------------------------------------------------------------------------------
FROM gcr.io/distroless/cc-debian12:nonroot

COPY --from=backend /app/target/release/bt-server /bt-server
COPY --from=web /app/target/dx/bt-web/release/web/public /assets

# Shipped content is read-only and part of the image.  Only the state directory is a volume.
COPY --chown=0:0 data /app/data
COPY --from=backend --chown=65532:65532 /app/state /data

ENV BT_DB_URL=sqlite:///data/brewtarget.sqlite \
    BT_DATA_DIR=/app/data \
    BT_STATE_DIR=/data \
    BT_ASSETS_DIR=/assets \
    BT_BIND=0.0.0.0 \
    BT_PORT=8080 \
    TMPDIR=/data

VOLUME ["/data"]
EXPOSE 8080
USER 65532:65532

# Distroless has no shell, `wget` or `curl`, so the server asks its own `/healthz`.  It reads
# `BT_PORT` (and `BT_BIND`) at run time, so a changed port does not report itself unhealthy.
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --retries=3 \
    CMD ["/bt-server", "--healthcheck"]

ENTRYPOINT ["/bt-server"]
