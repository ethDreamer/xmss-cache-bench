FROM --platform=$BUILDPLATFORM rust:1.99-slim-bookworm@sha256:f2c004e3d2d8b547e8cf7ffbc29205385f4e71d23e53e4e383065db5e9f822cd AS prepare
WORKDIR /build
RUN apt-get update && apt-get install -y --no-install-recommends python3 \
    && rm -rf /var/lib/apt/lists/*
COPY bench.py Cargo.toml Cargo.lock bridge.rs vrf_bridge.rs ./
COPY examples/vrf_fixture.rs ./examples/
RUN python3 bench.py --prepare

FROM prepare AS build
ARG TARGETARCH
ARG BUILDARCH
RUN set -eu; \
    case "$TARGETARCH" in \
        amd64) arch=x86_64; compiler=gcc-x86-64-linux-gnu ;; \
        arm64) arch=aarch64; compiler=gcc-aarch64-linux-gnu ;; \
        *) echo "Unsupported architecture: $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    echo "$arch-unknown-linux-gnu" > /build/triple; \
    if [ "$TARGETARCH" != "$BUILDARCH" ]; then \
        apt-get update; \
        apt-get install -y --no-install-recommends "$compiler" "libc6-dev-$TARGETARCH-cross"; \
        rustup target add "$arch-unknown-linux-gnu"; \
    fi
ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc \
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
COPY src ./src
RUN set -eu; \
    triple="$(cat /build/triple)"; \
    cargo build --release --locked --target "$triple"; \
    cp "target/$triple/release/xmss-cache-bench" /build/xmss-cache-bench; \
    mkdir /build/reports

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
ARG VCS_REF
LABEL org.opencontainers.image.title="leanXMSS and leanVRF cache benchmark" \
      org.opencontainers.image.description="Compare ERC-8519 tree cache levels using eth-xmss-vrf on public test keys" \
      org.opencontainers.image.source="https://github.com/ethDreamer/xmss-cache-bench" \
      org.opencontainers.image.revision="$VCS_REF"
WORKDIR /bench
COPY --from=prepare /build/.deps/erc8517-case2-l10.treecache .deps/
COPY --from=prepare /build/.deps/erc8517-case0-l13.vrfcache .deps/
COPY --from=prepare /build/.deps/eth-xmss-vrf-0.4.1/LICENSE-* /usr/share/doc/eth-xmss-vrf/
COPY --from=prepare /build/.deps/upstream-signer/LICENSE-* /usr/share/doc/upstream-signer/
COPY --from=build --chown=65532:65532 /build/reports/ target/
COPY --from=build /build/xmss-cache-bench /usr/local/bin/xmss-cache-bench
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/xmss-cache-bench"]
