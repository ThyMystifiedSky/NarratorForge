# A headless NarratorForge hub: the library, the jobs and the web UI, for a server such as an
# Unraid box. It has no Python workers or models: GPU work runs on a GPU node, a computer
# with a graphics card that connects to it (docs/user/unraid.md). Published to
# ghcr.io/thymystifiedsky/narratorforge by .github/workflows/docker.yml.

FROM node:26-slim AS web
WORKDIR /src/apps/web
COPY apps/web/package.json apps/web/package-lock.json ./
RUN npm ci
COPY apps/web/ ./
RUN npm run build

FROM rust:1.99-slim-trixie AS server
RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p nf-cli

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ffmpeg ca-certificates libssl3t64 util-linux \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /data /library /app/workers
COPY --from=server /src/target/release/narratorforge /usr/local/bin/narratorforge
COPY --from=web /src/apps/web/dist /app/web
COPY --chmod=755 deploy/entrypoint.sh /usr/local/bin/narratorforge-entrypoint
LABEL org.opencontainers.image.title="NarratorForge"       org.opencontainers.image.description="Audiobook voice training and production studio (headless server)"       org.opencontainers.image.source="https://github.com/ThyMystifiedSky/NarratorForge"
ENV NARRATORFORGE_DATA_DIR=/data \
    NARRATORFORGE_WEB_DIR=/app/web \
    NARRATORFORGE_WORKERS_DIR=/app/workers \
    NARRATORFORGE_BIND=0.0.0.0:7878
VOLUME ["/data"]
EXPOSE 7878
# NARRATORFORGE_API_TOKEN (24+ characters) protects the API; the entrypoint makes one if unset.
# PUID and PGID (default 99 and 100) choose who owns the files.
ENTRYPOINT ["narratorforge-entrypoint"]
CMD ["narratorforge", "serve", "--library-root", "/library"]
