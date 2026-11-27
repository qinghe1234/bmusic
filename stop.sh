#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
docker compose down
echo "已停止。数据在 ./music 和 ./data，没删。"
