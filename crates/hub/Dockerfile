# lockdown-hub: a static musl binary on distroless (no shell, no package
# manager). Build from the repo root:
#   docker build -f crates/hub/Dockerfile .

FROM rust:1.97-alpine AS build
RUN apk add --no-cache musl-dev gcc
WORKDIR /src

# Dependencies first, in their own layer, so source changes don't rebuild them.
COPY Cargo.toml Cargo.lock ./
COPY crates/protocol/Cargo.toml crates/protocol/
COPY crates/hub/Cargo.toml crates/hub/
# The desktop agent is a workspace member too; cargo only needs its manifest.
COPY crates/agent/Cargo.toml crates/agent/
RUN mkdir -p crates/protocol/src crates/hub/src crates/agent/src \
 && touch crates/protocol/src/lib.rs \
 && echo 'fn main() {}' > crates/hub/src/main.rs \
 && echo 'fn main() {}' > crates/agent/src/main.rs \
 && cargo build --release --locked -p lockdown-hub \
 && rm -rf crates/protocol/src crates/hub/src crates/agent/src

COPY crates crates
# Make sure cargo sees the real sources as newer than the placeholders.
RUN touch crates/protocol/src/lib.rs crates/hub/src/main.rs \
 && cargo build --release --locked -p lockdown-hub \
 && mkdir /data-dir

FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=build /src/target/release/lockdown-hub /usr/local/bin/lockdown-hub
COPY --from=build --chown=65532:65532 /data-dir /data
ENV LOCKDOWN_DATA=/data \
    LOCKDOWN_LISTEN=0.0.0.0:8080
VOLUME /data
EXPOSE 8080
USER nonroot
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s \
  CMD ["/usr/local/bin/lockdown-hub", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/lockdown-hub"]
CMD ["serve"]
