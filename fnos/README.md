# bmusic · fnOS 原生应用包

把 Rust 版 bmusic 打包成 fnOS「应用中心」可安装的 `.fpk`，**原生运行，不需要 Docker**。

- **应用名**：`bmusic`
- **版本**：`2.1.6`（修复残留进程占用任务数据库 / SQLite 锁）
- **架构**：`x86_64`（fnOS x86 设备）
- **安装包**：约 8.6 MB
- **访问方式**：仅通过 fnOS 统一网关 / 桌面 iframe 访问，不开放独立 TCP 端口
- **运行权限**：`run-as: package`（普通包用户 `bmusic`），**不再使用 root**
- **访问控制**：仅 fnOS 管理员账号可使用；所有业务接口校验网关注入的 `X-Trim-Userid` 与 `X-Trim-Isadmin=true`
- **转码依赖**：使用 fnOS 自带的 `/usr/bin/ffmpeg` 和 `/usr/bin/ffprobe`
- **数据目录**：`/vol3/@appdata/bmusic`（登录配置、任务库、缓存、日志）
- **音乐共享目录**：`/var/apps/bmusic/shares/bmusic/music`（物理路径 `/vol3/@appshare/bmusic/music`）

## 2.1.6 任务库锁与残留进程修复

- 停止应用时不再只依赖 `app.pid`：若 pid 文件丢失、过期或进程是未登记的残留实例，会按可执行文件名 `bmusic-probe` 兜底查找当前用户的全部实例并停止（先 TERM，15 秒后仍未退出则 KILL）。
- 启动应用前先回收同一用户下未登记的 bmusic 残留进程，再清理旧 `app.pid` 与 `app.sock` 后拉起新实例，避免旧进程仍占用 `tasks.sqlite3` 锁、新实例报「任务数据库正由另一个服务使用」。
- 健康检查失败或超时时，会回收本次拉起的子进程并清理 pid/socket，不再留下孤儿进程占锁。
- 健康检查等待上限由 45 秒延长到 90 秒，可用环境变量 `BMUSIC_HEALTH_TIMEOUT` 调整（慢速存储、首次扫描等场景更稳）。
- `status` 同步识别未写入 pid 文件的运行实例。

## 2.1.4 / 2.1.5 授权目录支持

- 接入 fnOS 的目录授权机制：用户在「应用设置 → 可访问文件」中添加的文件夹，会通过 `TRIM_DATA_ACCESSIBLE_PATHS` 环境变量传入应用。
- 同时读取应用声明的共享目录 `TRIM_DATA_SHARE_PATHS`，与默认音乐目录一起加入允许的下载根目录列表。
- 应用内「下载保存目录」选择器会自动列出默认音乐目录、应用共享目录和用户已授权的可访问目录；可以直接选择授权目录，或在其子目录中新建文件夹并使用。
- 用户修改应用设置中的「可访问文件」后，fnOS 会调用 `config_callback` 重启应用，新授权目录随后出现在选择器中。
- `config_callback` 会把最新的授权目录写入应用数据目录的 `authorized_paths`（0600）；当通过 `appcenter-cli start` 等方式启动且环境变量缺失时，启动脚本会回退读取该文件。卸载应用时会清理此文件。
- 写入前仍会校验真实路径位于允许根目录内、目录可写，并拒绝 `..` 穿越与符号链接逃逸。

## 2.1.3 安全加固

- 新增逐级目录创建校验：先检查路径上是否存在符号链接、每个目录是否都在音乐共享根目录内，再逐级创建，避免先创建后校验的竞态或符号链接逃逸。
- 文件接口改为只开放允许目录内已存在的普通文件，拒绝目录与符号链接；自动整理、识别和文件下载路径一并使用同一校验。
- 生成的封面 `cover.jpg` 与视频文件统一设置 `0644` 权限，封面写入拒绝符号链接目录。
- 网关鉴权仅豁免精确的 `/healthz` 路径；浏览器跨站保护收紧为只接受同源请求。
- 启动脚本不再包含 root 下的 chown 逻辑，并显式拒绝以 root 启动 bmusic 服务。
- 补齐目录越界、封面权限、网关鉴权与同站校验测试（共 33 项）。

## 2.1.2 安全加固

- 应用权限改为 `run-as: package`，服务以普通用户 `bmusic` 运行，不再以 root 启动。
- 移除 TCP 监听：应用只监听 `${TRIM_APPDEST}/app.sock`（权限 `0600`），由 fnOS 统一网关转发 `/app/bmusic/` 请求。
- 所有业务接口要求网关注入的管理员身份：匿名/无登录头返回 `401`，非管理员返回 `403`；仅 `/healthz` 健康检查豁免。
- 统一入口配置 `allUsers: false`、`control.accessPerm: readonly`，仅管理员可见和操作。
- 文件与目录接口限制在 bmusic 共享音乐目录内：`/api/fs`、`/api/outdir` 拒绝目录穿越和符号链接逃逸；`/api/file`、`/api/cover`、`/api/reveal` 仅操作已完成且真实路径位于允许目录内的文件。
- 下载目录只能选择 `music` 共享目录及其子目录，并可在其中新建文件夹。
- 保留 2.1.1 的统一网关内嵌窗口修复与安装健康检查修复。

## 功能

- B 站搜索、BV 号 / 分享链接 / 短链解析、视频分 P 选择
- 在线试听与视频预览（统一网关下同样可用）
- 最高可用音质自动选择，Hi-Res 无损优先；支持 FLAC / MP3 / M4A / WAV / AAC / OPUS
- SQLite 任务持久化、断点续传、SSE 实时进度、取消 / 重试 / 删除记录
- 标签编辑、封面嵌入、歌曲信息匹配、自动改名、重复歌曲检测
- 应用内浏览并修改下载目录（默认 bmusic 音乐目录，以及 fnOS 应用设置中授权的可访问目录）
- 通过统一网关以 iframe 窗口内嵌在 fnOS 桌面，不跳转新标签页

## 目录结构

```text
bmusic-fnos/
├── manifest                 # 应用清单（appname=bmusic，version=2.1.6）
├── ICON.PNG / ICON_256.PNG  # 应用中心图标
├── config/
│   ├── privilege            # 运行权限（run-as: package，bmusic）
│   └── resource             # data-share 共享目录（bmusic/music、bmusic）
├── app/
│   ├── bmusic-probe         # x86_64 Rust 二进制
│   └── ui/
│       ├── config           # iframe + 统一网关 /app/bmusic（仅管理员）
│       └── images/          # 应用图标
├── cmd/
│   ├── common.sh            # 启动 / 停止 / Unix Socket 健康检查 / 环境变量
│   ├── main                 # start / stop / status
│   ├── install_callback     # 安装后启动
│   ├── config_callback      # 配置回调：重写环境并重启
│   ├── upgrade_callback     # 升级后重启
│   └── uninstall_callback   # 卸载时停止进程
├── wizard/                  # 安装 / 配置 / 升级向导（仅说明，无端口填写）
├── tools/make_icons.py      # 图标生成脚本
└── .gitignore               # 忽略二进制与安装包构建产物
```

## 构建

在仓库根目录执行：

```bash
# 1. 构建 Linux x86_64 静态 musl 二进制
cargo build --release --offline --target x86_64-unknown-linux-musl

# 2. 放入 fnOS 包并签名打包（在仓库根目录执行）
cp target/x86_64-unknown-linux-musl/release/bmusic-probe app/bmusic-probe
chmod 755 app/bmusic-probe
./tools/fnpack build --key ./developer.key --cert /path/to/developer.crt
```

仅修改 `cmd/` 下的启动/停止脚本时无需重新编译 Rust，提升 `manifest` 中的 `version` 后直接执行第 2 步签名打包即可。仅本地调试可使用 `./tools/fnpack build --nosign -d .`；上架应用中心请使用正式签名证书。`fnpack` 可使用 [fnOS 官方工具](https://github.com/TianFengSong/fnpack) 或系统已安装版本。

## 安装

### 应用中心界面

在 fnOS **应用中心 → 手动安装**，选择 `bmusic.fpk`。安装过程无需填写端口，安装完成后在桌面或应用中心点击 bmusic 图标，由 fnOS 统一网关打开应用窗口。

### 命令行

```bash
appcenter-cli install-fpk bmusic.fpk -v 3
appcenter-cli list
appcenter-cli status bmusic
appcenter-cli start bmusic
appcenter-cli stop bmusic
appcenter-cli uninstall bmusic
```

> **升级 / 卸载前请备份 `/vol3/@appdata/bmusic/config.json` 与任务库**：本应用脚本不会删除用户数据，但 fnOS 卸载应用时可能清理 `@appdata` 下的配置和任务库。

## 访问与鉴权

- **桌面入口**：`http://<NAS>:5666/app/bmusic/`（通过 fnOS 统一网关以 iframe 窗口打开）
- **直连端口**：无。2.1.2 起不再监听 `0.0.0.0:8772` 或任何 TCP 端口。
- **健康检查**：仅通过 Unix Socket 检查，例如：
  ```bash
  curl --unix-socket /var/apps/bmusic/target/app.sock http://localhost/healthz
  ```
- **网关鉴权**：fnOS 统一网关会校验登录会话，并转发 `X-Trim-Userid`、`X-Trim-Isadmin`、`X-Trim-Username`。应用要求非空数字用户 ID 且 `X-Trim-Isadmin` 为 `true`；未通过时业务接口返回 `401/403`。
- `app/ui/config` 使用 `type: iframe`、`gatewayPrefix: /app/bmusic`、`gatewaySocket: app.sock`、`url: /app/bmusic/`、`allUsers: false`；进程监听 `${TRIM_APPDEST}/app.sock`。

## 数据位置

| 内容 | 位置 |
| --- | --- |
| 音乐文件 | 默认 `/var/apps/bmusic/shares/bmusic/music`（物理路径 `/vol3/@appshare/bmusic/music`），只能在其中选择或新建子目录 |
| 配置 / 登录状态 | `/vol3/@appdata/bmusic/config.json` |
| 任务数据库 | `/vol3/@appdata/bmusic/tasks.sqlite3` |
| 缓存 | `/vol3/@appdata/bmusic/cache`（默认上限 8GB） |
| 服务日志 | `/vol3/@appdata/bmusic/fnos-bmusic.log` |
| PID / 环境变量 | `/vol3/@appdata/bmusic/app.pid`、`bmusic.env` |

### 在应用里修改下载目录

打开 bmusic → 顶部「设置下载目录」，可以：

- 浏览 bmusic 共享音乐目录（`/var/apps/bmusic/shares/bmusic/music`）及其子文件夹；
- 在当前目录下新建文件夹并设为下载目录；
- 配置持久化到 `config.json`，重启、升级后继续生效。

出于安全审核要求，2.1.2 起不再允许直接访问 `/vol1`、`/vol2`、`/vol3`、`/vol02` 等存储空间根目录或其他应用目录；2.1.4 起可在 fnOS「应用设置 → 可访问文件」授权具体文件夹，授权目录会出现在 bmusic 下载目录选择器中，并可选择其内的子目录。若旧配置中的下载目录不在新允许范围内，启动时会自动回退到 bmusic 共享音乐目录。

## 卸载

在应用中心卸载会先停止 bmusic 进程并删除 Unix Socket。共享目录中的音乐文件不会由本应用脚本删除；但 **fnOS 可能清理应用数据目录**，因此卸载前请备份配置与任务库。

## 常见问题

- **无法从浏览器直接打开 `:8772`**：这是安全加固后的预期行为，2.1.2 起不开放 TCP 端口；请从 fnOS 应用桌面/应用中心进入，且需使用管理员账号。
- **出现 401 / 403**：请通过 fnOS 统一网关访问并使用管理员账号；直连 Unix Socket 的请求必须带有网关管理员头，普通客户端无法直接访问（Socket 权限为 `0600`）。
- **无法选择其他存储空间目录**：为通过文件接口安全审核，只能访问 bmusic 共享音乐目录及 fnOS「应用设置 → 可访问文件」中已授权的文件夹；请先在应用设置里添加并授予读写权限，再重新打开 bmusic 的选择器。
- **无法登录 B 站 / Hi-Res 需要登录**：登录状态保存在 `config.json`；重新登录请在 bmusic 网页右上角操作。
- **没有 ffmpeg / 转码失败**：原生版使用 fnOS 自带的 `/usr/bin/ffmpeg`；检查系统是否被精简掉 FFmpeg。
- **旧容器仍占用 8770 端口**：本包不会操作 Docker；旧容器是独立服务，与 bmusic 原生应用无关。
- **启用时报「任务数据库正由另一个服务使用 / lock acquisition failed」**：通常是旧的 `bmusic-probe` 进程异常残留、`app.pid` 丢失但仍在占用 `tasks.sqlite3` 锁。2.1.6 起 stop 与 start 都会按进程名兜底清理同用户残留实例；若仍遇到，可重启 NAS 或由管理员结束残留的 `bmusic-probe` 进程后再启用，**不要删除 `/vol3/@appdata/bmusic` 下的任务数据库文件**。
- **更新原生版**：替换 `app/bmusic-probe`（仅改脚本时改 `cmd/` 即可）并提升 `manifest` 的 `version`，重新签名打包；升级前备份 `config.json`。
