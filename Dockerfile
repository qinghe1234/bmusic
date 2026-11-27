# syntax=docker/dockerfile:1
#
# 基础镜像用 alpine 官方镜像 + apk 装 python3，而不是 python:3.x-alpine。
# 原因：国内多数网络拉不动 Docker Hub 的 python 官方镜像，但 alpine:latest
# 往往已经在本地（或能通过任意加速源拿到），apk 源也基本都通。
# 本项目只用 Python 标准库，不挑具体小版本。
#
# 需要指定 alpine 版本可加 --build-arg ALPINE_VERSION=3.24
# 海外网络想用官方源可加 --build-arg APK_MIRROR=dl-cdn.alpinelinux.org
ARG ALPINE_VERSION=latest
FROM alpine:${ALPINE_VERSION}

ARG APK_MIRROR=mirrors.aliyun.com

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    BMUSIC_HOST=0.0.0.0 \
    BMUSIC_PORT=8770 \
    BMUSIC_OUT=/music \
    BMUSIC_WORKERS=3 \
    BMUSIC_CONFIG=/data/config.json \
    TZ=Asia/Shanghai

# python3：本项目零第三方依赖，标准库足够
# ffmpeg ：转码 mp3/flac/m4a，需带 libmp3lame / flac / aac 编码器
RUN sed -i "s|dl-cdn.alpinelinux.org|${APK_MIRROR}|g" /etc/apk/repositories \
 && apk add --no-cache python3 ffmpeg tzdata ca-certificates \
 && rm -rf /var/cache/apk/*

WORKDIR /app
COPY bmusic/ ./bmusic/
RUN mkdir -p /music /data

EXPOSE 8770
VOLUME ["/music", "/data"]

HEALTHCHECK --interval=30s --timeout=6s --start-period=15s --retries=3 \
  CMD python3 -c "import urllib.request,sys; r=urllib.request.urlopen('http://127.0.0.1:8770/api/config',timeout=5); sys.exit(0 if r.status==200 else 1)"

CMD ["python3", "bmusic/server.py"]
