# syntax=docker/dockerfile:1.7

ARG RUST_IMAGE=rust:1.97.1-slim-bookworm@sha256:99e09cb2284e2ddbb73a995deee3e91783fd04d177602ccf6eab326d778ee777
ARG SUPERLINK_IMAGE=flwr/superlink:1.32.1-py3.13-ubuntu24.04@sha256:631a75b37946ba2154805b97ee4210b7e2a53a009ae3fe305dec9009c0ecb07f
ARG TDAW_GIT_COMMIT
ARG TDAW_GIT_DIRTY

FROM ${RUST_IMAGE} AS rust-toolchain

FROM ${SUPERLINK_IMAGE} AS tdaw-py-builder

USER root
ENV CARGO_HOME=/usr/local/cargo \
    RUSTUP_HOME=/usr/local/rustup \
    PATH=/usr/local/cargo/bin:${PATH}

COPY --from=rust-toolchain /usr/local/cargo /usr/local/cargo
COPY --from=rust-toolchain /usr/local/rustup /usr/local/rustup

RUN apt-get update \
    && apt-get install --yes --no-install-recommends build-essential \
    && rm -rf /var/lib/apt/lists/* \
    && python -m pip install --no-cache-dir maturin==1.14.1

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN maturin build \
    --release \
    --locked \
    --compatibility linux \
    --manifest-path crates/tdaw-py/Cargo.toml \
    --out /wheels

FROM ${SUPERLINK_IMAGE}

ARG TDAW_GIT_COMMIT
ARG TDAW_GIT_DIRTY

ENV TDAW_GIT_COMMIT=${TDAW_GIT_COMMIT} \
    TDAW_GIT_DIRTY=${TDAW_GIT_DIRTY} \
    UV_PROJECT_ENVIRONMENT=/app/.venv \
    PATH=/app/.venv/bin:${PATH}

LABEL org.opencontainers.image.revision=${TDAW_GIT_COMMIT} \
      org.tdaw.git-dirty=${TDAW_GIT_DIRTY}

USER root
WORKDIR /app

COPY apps/federation/pyproject.toml /tmp/tdaw-fl/pyproject.toml
COPY apps/federation/LICENSE /tmp/tdaw-fl/LICENSE
COPY apps/federation/uv.lock /tmp/tdaw-fl/uv.lock
COPY apps/federation/src /tmp/tdaw-fl/src
COPY --from=tdaw-py-builder /wheels /tmp/wheels

RUN uv sync \
        --project /tmp/tdaw-fl \
        --locked \
        --no-cache \
        --no-dev \
        --no-editable \
    && uv pip install \
        --python /app/.venv/bin/python \
        --no-cache \
        /tmp/wheels/tdaw_py-*.whl \
    && rm -rf /tmp/tdaw-fl /tmp/wheels \
    && install -d --owner=app --group=app /app/state \
    && test "${#TDAW_GIT_COMMIT}" -eq 40 \
    && case "${TDAW_GIT_COMMIT}" in *[!0-9a-f]*) exit 1 ;; esac \
    && case "${TDAW_GIT_DIRTY}" in true|false) ;; *) exit 1 ;; esac

USER app
WORKDIR /app

ENTRYPOINT ["flower-superlink"]
