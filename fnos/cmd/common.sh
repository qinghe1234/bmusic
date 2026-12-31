#!/bin/bash
# Shared helpers for the native bmusic fnOS package.
# Runs as the package user; the binary only listens on the fnOS gateway socket.

APP_NAME="bmusic"
BIN_NAME="bmusic-probe"

APP_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APPDEST="${TRIM_APPDEST:-${APP_ROOT}/target}"
VAR_DIR="${TRIM_PKGVAR:-${APP_ROOT}/var}"
ENV_FILE="${VAR_DIR}/bmusic.env"
AUTHORIZED_FILE="${VAR_DIR}/authorized_paths"
LOG_FILE="${VAR_DIR}/fnos-bmusic.log"
PID_FILE="${VAR_DIR}/app.pid"
SOCKET_FILE="${APPDEST}/app.sock"
BIN="${APPDEST}/${BIN_NAME}"
MUSIC_DIR="${TRIM_MUSIC_DIR:-/var/apps/${TRIM_APPNAME:-bmusic}/shares/bmusic/music}"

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

load_env_file() {
    if [ -f "${ENV_FILE}" ]; then
        # shellcheck disable=SC1090
        . "${ENV_FILE}"
    fi
}

persist_authorized_paths() {
    # 配置回调由 fnOS 传入最新的授权目录；保存一份给 CLI 启动等环境变量缺失的场景使用。
    local force="${1:-0}"
    if [ "${force}" != "1" ] && [ -z "${TRIM_DATA_SHARE_PATHS:-}" ] && [ -z "${TRIM_DATA_ACCESSIBLE_PATHS:-}" ]; then
        return 0
    fi
    mkdir -p "${VAR_DIR}" 2>/dev/null || return 0
    {
        printf 'SHARE_PATHS=%s\n' "${TRIM_DATA_SHARE_PATHS:-}"
        printf 'ACCESSIBLE_PATHS=%s\n' "${TRIM_DATA_ACCESSIBLE_PATHS:-}"
    } > "${AUTHORIZED_FILE}" 2>/dev/null || true
    chmod 600 "${AUTHORIZED_FILE}" 2>/dev/null || true
}

load_authorized_paths() {
    [ -r "${AUTHORIZED_FILE}" ] || return 0
    local line
    while IFS= read -r line; do
        case "${line}" in
            SHARE_PATHS=*)
                if [ -z "${TRIM_DATA_SHARE_PATHS:-}" ]; then
                    TRIM_DATA_SHARE_PATHS="${line#SHARE_PATHS=}"
                fi
                ;;
            ACCESSIBLE_PATHS=*)
                if [ -z "${TRIM_DATA_ACCESSIBLE_PATHS:-}" ]; then
                    TRIM_DATA_ACCESSIBLE_PATHS="${line#ACCESSIBLE_PATHS=}"
                fi
                ;;
        esac
    done < "${AUTHORIZED_FILE}"
}

prepare_dirs() {
    mkdir -p "${VAR_DIR}" "${VAR_DIR}/cache" 2>/dev/null || fail_msg "无法创建应用数据目录：${VAR_DIR}"
    if [ ! -d "${MUSIC_DIR}" ]; then
        mkdir -p "${MUSIC_DIR}" 2>/dev/null || fail_msg "无法创建音乐共享目录：${MUSIC_DIR}"
    fi
}

write_env_file() {
    prepare_dirs
    persist_authorized_paths "${1:-0}"
    cat > "${ENV_FILE}" <<ENVVAR
BMUSIC_DATA_DIR=${VAR_DIR}
BMUSIC_MUSIC_DIR=${MUSIC_DIR}
ENVVAR
    chmod 600 "${ENV_FILE}" 2>/dev/null || true
    log_msg "env written: data=${VAR_DIR} music=${MUSIC_DIR}"
}

export_runtime_env() {
    # Gateway-only mode: no TCP listener is opened when BMUSIC_GATEWAY_SOCKET is set.
    load_authorized_paths
    export TRIM_DATA_SHARE_PATHS="${TRIM_DATA_SHARE_PATHS:-}"
    export TRIM_DATA_ACCESSIBLE_PATHS="${TRIM_DATA_ACCESSIBLE_PATHS:-}"
    # 可写根目录 = 应用默认音乐目录 + fnOS 用户授权的可访问目录 + 应用声明的共享目录。
    # fnOS 会在用户修改「可访问文件」后重新调用 config_callback 并注入这两个变量。
    local roots="${MUSIC_DIR}"
    local extra parts p
    for extra in "${TRIM_DATA_SHARE_PATHS:-}" "${TRIM_DATA_ACCESSIBLE_PATHS:-}"; do
        [ -n "${extra}" ] || continue
        IFS=':' read -r -a parts <<< "${extra}"
        for p in "${parts[@]}"; do
            [ -n "${p}" ] || continue
            case ":${roots}:" in
                *":${p}:"*) ;;
                *) roots="${roots}:${p}" ;;
            esac
        done
    done
    export BMUSIC_HOST="127.0.0.1"
    export BMUSIC_OUT="${MUSIC_DIR}"
    export BMUSIC_ALLOWED_OUT_ROOTS="${roots}"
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

# 列出当前用户的全部 bmusic 进程，不依赖 app.pid。
# 只匹配可执行文件名本身，避免误伤命令行里恰好带有 bmusic-probe 的 shell/grep。
find_bmusic_pids() {
    local user
    user="$(id -un 2>/dev/null || id -u 2>/dev/null || true)"
    [ -n "${user}" ] || return 0
    ps -eo pid=,user=,comm= 2>/dev/null | awk -v u="${user}" -v n="${BIN_NAME}" '
        $2 == u && ($3 == n || $3 ~ ("(^|/)" n "$")) { print $1 }
    '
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

# 先 TERM 等待，超时后 KILL，确保旧进程真正退出、释放 SQLite 锁和 Socket。
stop_pids() {
    local pid i alive
    for pid in "$@"; do
        [ -n "${pid}" ] || continue
        pid_is_bmusic "${pid}" || continue
        log_msg "stopping pid ${pid}"
        kill -TERM "${pid}" 2>/dev/null || true
    done
    for i in $(seq 1 15); do
        alive=0
        for pid in "$@"; do
            if pid_is_bmusic "${pid}"; then
                alive=1
                break
            fi
        done
        [ "${alive}" = "0" ] && break
        sleep 1
    done
    for pid in "$@"; do
        [ -n "${pid}" ] || continue
        if pid_is_bmusic "${pid}"; then
            log_msg "force killing pid ${pid}"
            kill -KILL "${pid}" 2>/dev/null || true
        fi
    done
}

is_running() {
    running_pid >/dev/null 2>&1 && return 0
    [ -n "$(find_bmusic_pids)" ]
}

wait_health() {
    local i pid code timeout="${BMUSIC_HEALTH_TIMEOUT:-90}"
    case "${timeout}" in
        ''|*[!0-9]*) timeout=90 ;;
    esac
    [ "${timeout}" -ge 1 ] 2>/dev/null || timeout=90
    command -v curl >/dev/null 2>&1 || return 1
    for i in $(seq 1 "${timeout}"); do
        pid="$(head -n 1 "${PID_FILE}" 2>/dev/null | tr -d '[:space:]')"
        [ -n "${pid}" ] && kill -0 "${pid}" 2>/dev/null || return 1
        code="$(curl --unix-socket "${SOCKET_FILE}" -s -o /dev/null -w '%{http_code}' --max-time 2 "http://localhost/healthz" 2>/dev/null || true)"
        [ "${code}" = "200" ] && return 0
        sleep 1
    done
    return 1
}

start_app() {
    if [ "$(id -u)" = "0" ]; then
        fail_msg "拒绝以 root 用户运行 bmusic"
    fi
    if running_pid >/dev/null; then
        log_msg "already running"
        return 0
    fi
    # pid 文件可能因异常退出、系统清理或旧版健康检查失败而丢失，但旧进程仍活着并占用
    # SQLite 锁。启动前先按进程名兜底清理同用户残留进程，避免新实例再次拿不到数据库锁。
    local orphan_pid
    while IFS= read -r orphan_pid; do
        [ -n "${orphan_pid}" ] || continue
        log_msg "start: cleaning untracked bmusic pid ${orphan_pid}"
        stop_pids "${orphan_pid}"
    done < <(find_bmusic_pids)

    [ -x "${BIN}" ] || fail_msg "缺少可执行文件：${BIN}"
    if [ ! -f "${ENV_FILE}" ]; then
        write_env_file
    else
        load_env_file
    fi
    prepare_dirs
    if [ ! -w "${APPDEST}" ]; then
        fail_msg "应用目录不可写：${APPDEST}"
    fi
    rm -f "${PID_FILE}" "${SOCKET_FILE}"
    export_runtime_env
    log_msg "starting native bmusic via fnOS gateway socket (user=$(id -un 2>/dev/null || echo unknown), ffmpeg: $(command -v ffmpeg || echo missing))"
    (
        cd "${APPDEST}" || exit 1
        exec "${BIN}" serve
    ) >> "${LOG_FILE}" 2>&1 &
    local child="$!" detail
    printf '%s' "${child}" > "${PID_FILE}"
    log_msg "pid=${child}"
    if wait_health; then
        log_msg "bmusic is healthy on gateway socket ${SOCKET_FILE}"
        return 0
    fi
    # 健康检查失败/超时：回收本次拉起的进程，避免留下占用数据库锁的孤儿进程。
    stop_pids "${child}"
    detail="$(tail -n 8 "${LOG_FILE}" 2>/dev/null | tr '\n' ' ')"
    rm -f "${PID_FILE}" "${SOCKET_FILE}"
    fail_msg "bmusic 健康检查失败：${detail}（完整日志：${LOG_FILE}）"
}

stop_app() {
    local tracked pid seen=""
    if tracked="$(running_pid)"; then
        seen="${tracked}"
    fi
    # 即使 app.pid 丢失或过期，也按可执行文件名兜底清理同用户的残留实例。
    while IFS= read -r pid; do
        [ -n "${pid}" ] || continue
        case " ${seen} " in
            *" ${pid} "*) continue ;;
        esac
        seen="${seen:+${seen} }${pid}"
    done < <(find_bmusic_pids)
    if [ -n "${seen}" ]; then
        # shellcheck disable=SC2086
        stop_pids ${seen}
    else
        log_msg "stop: no running process"
    fi
    rm -f "${PID_FILE}" "${SOCKET_FILE}"
    return 0
}
