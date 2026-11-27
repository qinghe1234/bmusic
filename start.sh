#!/usr/bin/env bash
# bmusic 一键启动：检查环境 → 生成 .env → 构建镜像 → 等健康 → 打印地址
set -euo pipefail
cd "$(dirname "$0")"

if ! command -v docker >/dev/null 2>&1; then
  echo "✗ 没找到 docker。先装 Docker Desktop：https://www.docker.com/products/docker-desktop/"
  exit 1
fi
if ! docker info >/dev/null 2>&1; then
  echo "✗ Docker 装了但没在跑。打开 Docker Desktop，等图标变绿再执行。"
  exit 1
fi
if docker compose version >/dev/null 2>&1; then
  DC="docker compose"
elif command -v docker-compose >/dev/null 2>&1; then
  DC="docker-compose"
else
  echo "✗ 没有 docker compose 插件，升级一下 Docker Desktop。"
  exit 1
fi

[ -f .env ] || { cp .env.example .env; echo "· 已生成 .env（端口 8770，下载到 ./music）"; }
mkdir -p music data

echo "· 构建镜像并启动（第一次 1~2 分钟，之后秒起）"
$DC up -d --build

PORT=$(grep -E '^BMUSIC_PORT=' .env 2>/dev/null | head -1 | cut -d= -f2 | tr -d ' "' || true)
PORT=${PORT:-8770}

printf "· 等待服务就绪"
for _ in $(seq 1 45); do
  cid=$($DC ps -q bmusic 2>/dev/null || true)
  st=$([ -n "$cid" ] && docker inspect --format '{{.State.Health.Status}}' "$cid" 2>/dev/null || echo starting)
  if [ "$st" = "healthy" ]; then
    echo " ✓"
    echo
    echo "  ┌─────────────────────────────────────────────┐"
    echo "  │  打开浏览器：http://127.0.0.1:${PORT}/"
    echo "  │  下载目录  ：$(pwd)/music"
    echo "  │  配置/登录 ：$(pwd)/data/config.json"
    echo "  └─────────────────────────────────────────────┘"
    echo
    echo "  第一次用建议在网页右上角点「未登录」粘贴 SESSDATA，能提高音质上限。"
    echo "  停止： ./stop.sh    看日志： docker compose logs -f"
    exit 0
  fi
  if [ "$st" = "unhealthy" ]; then
    echo " ✗"
    echo "健康检查失败，看日志： docker compose logs --tail 60"
    exit 1
  fi
  printf "."
  sleep 2
done
echo
echo "启动超时。看日志： docker compose logs --tail 60"
exit 1
