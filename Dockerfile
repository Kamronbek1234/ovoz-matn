FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY vendor vendor
COPY static static
COPY src src
RUN cargo build --release --locked

FROM debian:bookworm-slim AS models
RUN apt-get update && apt-get install -y --no-install-recommends curl ca-certificates
COPY scripts/models.sh /models.sh
RUN sh /models.sh /models

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg curl && rm -rf /var/lib/apt/lists/*
COPY --from=models /models /models
COPY --from=build /src/target/release/ovoz-matn /usr/local/bin/ovoz-matn
COPY LICENSE NOTICE.md /usr/share/doc/ovoz-matn/
ENV HOST=0.0.0.0 PORT=8300 MODELS_DIR=/models
USER nobody
EXPOSE 8300
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s CMD curl -fs http://127.0.0.1:8300/health >/dev/null
CMD ["ovoz-matn"]
