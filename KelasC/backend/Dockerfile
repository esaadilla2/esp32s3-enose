FROM rust:1.95-slim-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 && rm -rf /var/lib/apt/lists/* \
 && useradd -r -u 10001 app && mkdir -p /app/firmware && chown -R app /app
WORKDIR /app
COPY --from=build /app/target/release/backend /app/backend
USER app
ENV PORT=3000
EXPOSE 3000
CMD ["/app/backend"]