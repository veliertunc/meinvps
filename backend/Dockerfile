# ---- build ----
FROM rust:1-alpine AS builder
RUN apk add --no-cache musl-dev
WORKDIR /app

# Cache dependencies separately from source.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo build --release

COPY migrations ./migrations
COPY src ./src
# Bump mtime so cargo rebuilds the real crate instead of the cached stub.
RUN touch src/main.rs && cargo build --release

# ---- runtime ----
FROM alpine:3.22
RUN apk add --no-cache ca-certificates wget
COPY --from=builder /app/target/release/meinvps-server /usr/local/bin/meinvps-server
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=3s --start-period=20s --retries=5 \
  CMD wget -qO- http://127.0.0.1:8080/api/health || exit 1
CMD ["meinvps-server"]
