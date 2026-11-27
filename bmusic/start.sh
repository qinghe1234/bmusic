#!/bin/bash
# bmusic 一键启动 / 停止 / 查看状态
# 用法：./start.sh [start|stop|restart|status|log]
set -e
cd "$(dirname "$0")/.."
PORT="${BMUSIC_PORT:-8770}"
PIDF="/tmp/bmusic.pid"

is_up() { curl -s -o /dev/null -m 2 "http://127.0.0.1:$PORT/api/config"; }

stop_it() {
  if [ -f "$PIDF" ]; then kill -9 "$(cat "$PIDF")" 2>/dev/null || true; rm -f "$PIDF"; fi
  lsof -ti:"$PORT" 2>/dev/null | xargs kill -9 2>/dev/null || true
  sleep 0.5
  echo "已停止"
}

start_it() {
  if is_up; then echo "已在运行 → http://127.0.0.1:$PORT/"; return 0; fi
  nohup python3 bmusic/server.py >> /tmp/bmusic.log 2>&1 &
  echo $! > "$PIDF"
  for _ in $(seq 1 20); do sleep 0.4; if is_up; then break; fi; done
  if is_up; then
    echo "已启动 → http://127.0.0.1:$PORT/"
    python3 - <<'PY'
import json, urllib.request
d = json.load(urllib.request.urlopen("http://127.0.0.1:8770/api/config"))
print("保存目录:", d["out_dir"])
print("登录账号:", d.get("uname") or "未登录")
PY
  else
    echo "启动失败，看日志：tail -50 /tmp/bmusic.log"; exit 1
  fi
}

case "${1:-start}" in
  start)   start_it ;;
  stop)    stop_it ;;
  restart) stop_it; start_it ;;
  status)  if is_up; then echo "运行中 → http://127.0.0.1:$PORT/"; else echo "未运行"; fi ;;
  log)     tail -n "${2:-50}" /tmp/bmusic.log ;;
  *)       echo "用法: $0 [start|stop|restart|status|log]"; exit 1 ;;
esac
