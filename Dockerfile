# A headless NarratorForge hub: the library, the jobs and the web UI, for a server such as an
# Unraid box. It has no Python workers or models: GPU work runs on a GPU node, a computer
# with a graphics card that connects to it (docs/user/unraid.md).
#
# Not yet built or tested by the project: Docker is not available where it is developed.

FROM node:22-bookworm-slim AS web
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
    && apt-get install -y --no-install-recommends ffmpeg ca-certificates libssl3t64 \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /data /library /app/workers
COPY --from=server /src/target/release/narratorforge /usr/local/bin/narratorforge
COPY --from=web /src/apps/web/dist /app/web
ENV NARRATORFORGE_DATA_DIR=/data \
    NARRATORFORGE_WEB_DIR=/app/web \
    NARRATORFORGE_WORKERS_DIR=/app/workers \
    NARRATORFORGE_BIND=0.0.0.0:7878
VOLUME ["/data"]
EXPOSE 7878
# NARRATORFORGE_API_TOKEN (24+ characters) is required to listen beyond loopback.
CMD ["narratorforge", "serve", "--library-root", "/library"]
