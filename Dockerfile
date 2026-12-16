FROM rust:1.100-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/usr/local/cargo/git --mount=type=cache,target=/build/target cargo build --locked --release --bin get-hired && cp target/release/get-hired /build/get-hired

FROM node:22-bookworm-slim
LABEL org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.source="https://github.com/Naseer-010/Get-hired"
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates python3 poppler-utils tini && rm -rf /var/lib/apt/lists/*
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/browsers
WORKDIR /app
COPY LICENSE NOTICE ./
COPY sidecar/playwright/package*.json ./sidecar/playwright/
RUN cd sidecar/playwright && npm ci && npx playwright install --with-deps chromium
COPY sidecar/playwright/index.mjs ./sidecar/playwright/index.mjs
COPY --from=build /build/get-hired /usr/local/bin/get-hired
RUN useradd --create-home --uid 10001 agent && mkdir -p /data /config && chown -R agent:agent /data /config /opt/browsers
USER agent
ENV GET_HIRED_CONFIG=/config/config.toml GET_HIRED__DATABASE_PATH=/data/get-hired.db GET_HIRED__DATA_DIR=/data GET_HIRED__APPLY__CHROME_PATH="" GET_HIRED__APPLY__SCREENSHOTS_DIR=/data/screenshots GET_HIRED__APPLY__SIDECAR_SCRIPT=/app/sidecar/playwright/index.mjs
ENTRYPOINT ["/usr/bin/tini", "--", "get-hired"]
CMD ["--config", "/config/config.toml", "serve", "--foreground"]
