FROM rust:1.89-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --locked --release -p xgrass-live-gateway

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/xgrass-live-gateway /usr/local/bin/xgrass-live-gateway
USER nobody
EXPOSE 8787
ENTRYPOINT ["/usr/local/bin/xgrass-live-gateway"]
