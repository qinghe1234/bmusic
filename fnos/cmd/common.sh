#!/bin/bash
# Shared helpers for the native bmusic fnOS package.
# The binary is static; transcoding uses fnOS's /usr/bin/ffmpeg.

APP_NAME="bmusic"
BIN_NAME="bmusic-probe"
DEFAULT_PORT="8772"

APP_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APPDEST="${TRIM_APPDEST:-${APP_ROOT}/target}"
VAR_DIR="${TRIM_PKGVAR:-${APP_ROOT}/var}"
ENV_FILE="${VAR_DIR}/bmusic.env"
LOG_FILE="${VAR_DIR}/fnos-bmusic.log"
PID_FILE="${VAR_DIR}/app.pid"
SOCKET_FILE="${APPDEST}/app.sock"
BIN="${APPDEST}/${BIN_NAME}"
MUSIC_DIR="${TRIM_MUSIC_DIR:-/var/apps/${TRIM_APPNAME:-bmusic}/shares/bmusic/music}"
APP_USER="${TRIM_USERNAME:-${APP_NAME}}"
PKG_UID="$(id -u "${APP_USER}" 2>/dev/null || true)"
PKG_GID="$(id -g "${APP_USER}" 2>/dev/null || true)"
[ -n "${PKG_UID}" ] || PKG_UID=1000
[ -n "${PKG_GID}" ] || PKG_GID=1000

log_msg() {
    mkdir -p "${VAR_DIR}" 2>/dev/null || true
    printf '%s - %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*" >> "${LOG_FILE}" 2>/dev/null || true
}

fail_msg() {
    log_msg "ERROR: $*"
    if [ -n "${TRIM_TEMP_LOGFILE:-}" ]; then
        printf '%s\n' "$*" > "${TRIM_TEMP_LOGFILE}" 2>/dev/null || true
    fi
    exit 1
}

valid_port() {
    case "${1:-}" in
        ''|*[!0-9]*) return 1 ;;
    esac
    [ "$1" -ge 1 ] && [ "$1" -le 65535 ]
}

load_env_file() {
    if [ -f "${ENV_FILE}" ]; then
        # shellcheck disable=SC1090
        . "${ENV_FILE}"
    fi
}

resolve_port() {
    local p="${wizard_port:-${port:-}}"
    if ! valid_port "${p}" && [ -f "${ENV_FILE}" ]; then
        p="$(sed -n 's/^BMUSIC_PORT=//p' "${ENV_FILE}" | tail -n 1)"
    fi
    if ! valid_port "${p}"; then
        p="${TRIM_SERVICE_PORT:-}"
    fi
    if ! valid_port "${p}"; then
        p="${DEFAULT_PORT}"
    fi
    PORT="${p}"
}

prepare_dirs() {
    mkdir -p "${VAR_DIR}" "${VAR_DIR}/cache" 2>/dev/null || fail_msg "无法创建应用数据目录：${VAR_DIR}"
    if [ ! -d "${MUSIC_DIR}" ]; then
        mkdir -p "${MUSIC_DIR}" 2>/dev/null || fail_msg "无法创建音乐共享目录：${MUSIC_DIR}"
        chown "${PKG_UID}:${PKG_GID}" "${MUSIC_DIR}" 2>/dev/null || true
    fi
}

write_env_file() {
    resolve_port
    prepare_dirs
    cat > "${ENV_FILE}" <<EOF
BMUSIC_PORT=${PORT}
BMUSIC_DATA_DIR=${VAR_DIR}
BMUSIC_MUSIC_DIR=${MUSIC_DIR}
EOF
    chmod 600 "${ENV_FILE}" 2>/dev/null || true
    log_msg "env written: port=${PORT} data=${VAR_DIR} music=${MUSIC_DIR}"
}

export_runtime_env() {
    export BMUSIC_HOST="0.0.0.0"
    export BMUSIC_PORT="${PORT}"
    export BMUSIC_OUT="${MUSIC_DIR}"
    export BMUSIC_ALLOWED_OUT_ROOTS="/vol1:/vol2:/vol3:/vol02:${MUSIC_DIR}"
    export BMUSIC_ADOPT_OWNER="1"
    export BMUSIC_CACHE_DIR="${VAR_DIR}/cache"
    export BMUSIC_CONFIG="${VAR_DIR}/config.json"
    export BMUSIC_DB="${VAR_DIR}/tasks.sqlite3"
    export BMUSIC_GATEWAY_SOCKET="${SOCKET_FILE}"
    export BMUSIC_WORKERS="${BMUSIC_WORKERS:-3}"
    export BMUSIC_CACHE_MAX="${BMUSIC_CACHE_MAX:-8GB}"
    export HOME="${VAR_DIR}"
    export TZ="${TZ:-Asia/Shanghai}"
    export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
}

pid_is_bmusic() {
    local pid="${1:-}"
    [ -n "${pid}" ] || return 1
    kill -0 "${pid}" 2>/dev/null || return 1
    if [ -r "/proc/${pid}/cmdline" ]; then
        tr '\0' ' ' < "/proc/${pid}/cmdline" 2>/dev/null | grep -q "${BIN_NAME}"
    else
        ps -p "${pid}" -o command= 2>/dev/null | grep -q "${BIN_NAME}"
    fi
}

running_pid() {
    local pid
    [ -r "${PID_FILE}" ] || return 1
    pid="$(head -n 1 "${PID_FILE}" | tr -d '[:space:]')"
    if pid_is_bmusic "${pid}"; then
        printf '%s' "${pid}"
        return 0
    fi
    return 1
}

wait_health() {
    local i pid code
    command -v curl >/dev/null 2>&1 || return 1
    for i in $(seq 1 45); do
        pid="$(head -n 1 "${PID_FILE}" 2>/dev/null | tr -d '[:space:]')"
        [ -n "${pid}" ] && kill -0 "${pid}" 2>/dev/null || return 1
        code="$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "http://127.0.0.1:${PORT}/healthz" 2>/dev/null || true)"
        [ "${code}" = "200" ] && return 0
        sleep 1
    done
    return 1
}

start_app() {
    if running_pid >/dev/null; then
        log_msg "already running"
        return 0
    fi
    [ -x "${BIN}" ] || fail_msg "缺少可执行文件：${BIN}"
    if [ ! -f "${ENV_FILE}" ]; then
        write_env_file
    else
        load_env_file
        resolve_port
    fi
    prepare_dirs
    rm -f "${SOCKET_FILE}"
    export_runtime_env
    log_msg "starting native bmusic on port ${PORT} (ffmpeg: $(command -v ffmpeg || echo missing))"
    (
        cd "${APPDEST}" || exit 1
        exec "${BIN}" serve
    ) >> "${LOG_FILE}" 2>&1 &
    printf '%s' "$!" > "${PID_FILE}"
    log_msg "pid=$!"
    if wait_health; then
        log_msg "bmusic is healthy on port ${PORT}"
        return 0
    fi
    local detail
    detail="$(tail -n 8 "${LOG_FILE}" 2>/dev/null | tr '\n' ' ')"
    rm -f "${PID_FILE}"
    fail_msg "bmusic 健康检查失败：${detail}（完整日志：${LOG_FILE}）"
}

stop_app() {
    local pid i
    if pid="$(running_pid)"; then
        log_msg "stopping pid ${pid}"
        kill -TERM "${pid}" 2>/dev/null || true
        for i in $(seq 1 15); do
            pid_is_bmusic "${pid}" || break
            sleep 1
        done
        if pid_is_bmusic "${pid}"; then
            log_msg "force killing pid ${pid}"
            kill -KILL "${pid}" 2>/dev/null || true
        fi
    else
        log_msg "stop: no running process"
    fi
    rm -f "${PID_FILE}" "${SOCKET_FILE}"
    return 0
}
