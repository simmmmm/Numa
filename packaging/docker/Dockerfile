FROM --platform=$BUILDPLATFORM rust:1.98-trixie AS build
ARG JOBS=4
ARG TARGETARCH
RUN case "${TARGETARCH}" in \
        arm64) A=aarch64 SHA=e15ff8b5d85afe6c144d97c6fd432254bf76a219daaf17658087d6ecb3e8f0bb ;; \
        *) A=x64 SHA=a3e1b79d7bb1bf09696ce675f49e4064e6c81f6202b8225624fff0e93f8d6407 ;; \
    esac \
 && mkdir -p /opt/onnxruntime /out/usr/lib/numa \
 && curl -sSfL "https://github.com/simmmmm/Numa/releases/download/onnxruntime-1.28.0/onnxruntime-linux-$A-1.28.0.tgz" -o /tmp/ort.tgz \
 && echo "$SHA  /tmp/ort.tgz" | sha256sum -c \
 && tar -xzf /tmp/ort.tgz --strip-components=1 -C /opt/onnxruntime \
 && rm /tmp/ort.tgz \
 && cp -P /opt/onnxruntime/lib/libonnxruntime.so.* /out/usr/lib/numa/
RUN apt-get update && apt-get install -y --no-install-recommends cmake nasm && rm -rf /var/lib/apt/lists/*
ENV ORT_LIB_PATH=/opt/onnxruntime/lib ORT_PREFER_DYNAMIC_LINK=1 \
    RUSTFLAGS="-C link-arg=-Wl,-rpath,/usr/lib/numa"
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    if [ "${TARGETARCH}" = arm64 ] && [ "$(uname -m)" != aarch64 ]; then \
        T=aarch64-unknown-linux-gnu \
     && apt-get update && apt-get install -y --no-install-recommends gcc-aarch64-linux-gnu g++-aarch64-linux-gnu \
     && rm -rf /var/lib/apt/lists/* \
     && rustup target add "$T" \
     && CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
        CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc CXX_aarch64_unknown_linux_gnu=aarch64-linux-gnu-g++ \
        cargo build --release --locked -p numa-server -j "${JOBS}" --target "$T" \
     && cp "target/$T/release/numa-server" /usr/local/bin/numa-server; \
    else \
        cargo build --release --locked -p numa-server -j "${JOBS}" \
     && cp target/release/numa-server /usr/local/bin/numa-server; \
    fi

FROM debian:trixie-slim
LABEL org.opencontainers.image.source=https://github.com/simmmmm/numa-home
LABEL org.opencontainers.image.licenses=GPL-3.0-or-later
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl tar tzdata libvulkan1 mesa-vulkan-drivers ffmpeg \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/numa-server /usr/local/bin/numa-server
COPY --from=build /out/usr/lib/numa/ /usr/lib/numa/
COPY LICENSE data/THIRD_PARTY_LICENSES-server.txt data/MODELS-LICENSES.txt data/places/NOTICE.txt /usr/share/doc/numa-home/
COPY data/onnxruntime/ /usr/share/doc/numa-home/onnxruntime/
COPY data/map/NOTICE.txt /usr/share/doc/numa-home/MAP-NOTICE.txt
ENV NUMA_HOME_PHOTOS=/photos NUMA_HOME_SENT=/sent NUMA_HOME_DATA=/data NUMA_HOME_CARDS=/cards NUMA_HOME_PORT=8283
VOLUME ["/photos", "/sent", "/data"]
EXPOSE 8283
HEALTHCHECK --interval=1m --timeout=5s CMD curl -fsS http://localhost:8283/api/v1/status || exit 1
CMD ["numa-server"]
