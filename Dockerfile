FROM rust:1.95-slim-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY web/ web/
RUN --mount=type=cache,id=bmusic-registry,target=/usr/local/cargo/registry \
    cargo build --release --locked --bin bmusic-probe

FROM debian:bookworm-slim
# 默认走官方源；国内构建慢或遇到 502 可加 --build-arg APT_MIRROR=mirrors.aliyun.com
ARG APT_MIRROR=deb.debian.org
RUN --mount=type=cache,target=/var/cache/apt,sharing=locked \
    --mount=type=cache,target=/var/lib/apt/lists,sharing=locked \
    grep -rl 'deb.debian.org' /etc/apt | xargs -r sed -i "s|deb.debian.org|${APT_MIRROR}|g" \
    && apt-get -o Acquire::Retries=5 update \
    && apt-get -o Acquire::Retries=5 install -y --no-install-recommends ca-certificates curl ffmpeg \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o 65532 -g 65532 /music /cache /data
COPY --from=build /build/target/release/bmusic-probe /usr/local/bin/bmusic-probe
USER 65532:65532
ENV BMUSIC_HOST=0.0.0.0 BMUSIC_PORT=8771
ENV BMUSIC_OUT=/music BMUSIC_CACHE_DIR=/cache BMUSIC_CONFIG=/data/config.json
EXPOSE 8771
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
    CMD curl -fsS "http://127.0.0.1:${BMUSIC_PORT}/healthz" || exit 1
ENTRYPOINT ["bmusic-probe"]
CMD ["serve"]
