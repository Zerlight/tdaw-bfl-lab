# syntax=docker/dockerfile:1.7

ARG TDAW_GIT_COMMIT
ARG TDAW_GIT_DIRTY

FROM flwr/supernode:1.32.1-py3.13-ubuntu24.04@sha256:0434a6aea11b30575f6702b694a23f7cf6fc0eee8af4efb06e599cd796d44cc8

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

RUN uv sync \
        --project /tmp/tdaw-fl \
        --locked \
        --no-cache \
        --no-dev \
        --no-editable \
    && rm -rf /tmp/tdaw-fl \
    && test "${#TDAW_GIT_COMMIT}" -eq 40 \
    && case "${TDAW_GIT_COMMIT}" in *[!0-9a-f]*) exit 1 ;; esac \
    && case "${TDAW_GIT_DIRTY}" in true|false) ;; *) exit 1 ;; esac

USER app
WORKDIR /app

ENTRYPOINT ["flower-supernode"]
