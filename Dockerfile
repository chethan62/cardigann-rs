# syntax=docker/dockerfile:1
FROM rust:1-slim AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked --bin cardigann-server --bin cardigann

# Same Debian release as the builder (rust:1-slim is trixie, glibc 2.41).
FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/cardigann-server /usr/local/bin/cardigann-server
COPY --from=build /src/target/release/cardigann /usr/local/bin/cardigann
ENV CARDIGANN_DIR=/data/definitions \
    CARDIGANN_PORT=8080 \
    CARDIGANN_BIND=0.0.0.0 \
    CARDIGANN_TIMEOUT=12
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s CMD ["/usr/local/bin/cardigann", "version"]
ENTRYPOINT ["cardigann-server"]
