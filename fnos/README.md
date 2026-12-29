# bmusic · fnOS 原生应用包

把 Rust 版 bmusic 打包成 fnOS「应用中心」可安装的 `.fpk`，**原生运行，不需要 Docker**。

- **应用名**：`bmusic`
- **版本**：`2.1.1`
- **架构**：`x86_64`（fnOS x86 设备）
- **默认端口**：`8772`（安装时可修改）
- **安装包**：约 **8.6 MB**，见 [Releases · v2.1.1-fnos](https://github.com/qinghe1234/bmusic/releases/tag/v2.1.1-fnos)
- **转码依赖**：使用 fnOS 自带的 `/usr/bin/ffmpeg` 和 `/usr/bin/ffprobe`
- **运行权限**：应用权限为 `run-as: root`，用于访问各存储空间；下载完成的音频、封面和新建目录会自动归属到下载目录的属主
- **数据目录**：`/vol3/@appdata/bmusic`（登录配置、任务库、缓存、日志）
- **音乐共享目录**：`/var/apps/bmusic/shares/bmusic/music`，可在应用内修改

## 2.1.1 修复

- 修复通过 fnOS 统一网关内嵌窗口访问时，在线试听 / 视频预览地址未带 `/app/bmusic` 前缀导致无法播放的问题。
- 修复安装时进程刚启动、健康检查误判失败导致的安装回滚（`code 10238`）。

## 功能

- B 站搜索、BV 号 / 分享链接 / 短链解析、视频分 P 选择
- 在线试听与视频预览（统一网关下同样可用）
- 最高可用音质自动选择，Hi-Res 无损优先；支持 FLAC / MP3 / M4A / WAV / AAC / OPUS
- SQLite 任务持久化、断点续传、SSE 实时进度、取消 / 重试 / 删除记录
- 标签编辑、封面嵌入、歌曲信息匹配、自动改名、重复歌曲检测
- 应用内浏览并修改下载目录，支持 `/vol1`、`/vol2`、`/vol3`、`/vol02` 和默认共享目录
- 通过统一网关以 iframe 窗口内嵌在 fnOS 桌面，不跳转新标签页

## 目录结构

```text
fnos/
├── manifest                 # 应用清单（appname=bmusic，version=2.1.1）
├── ICON.PNG / ICON_256.PNG  # 应用中心图标
├── config/
│   ├── privilege            # 运行权限（run-as: root）
│   └── resource             # data-share 共享目录（bmusic/music、bmusic）
├── app/
│   ├── bmusic-probe         # 需构建放入的 x86_64 Rust 二进制
│   └── ui/
│       ├── config           # iframe + 统一网关 /app/bmusic
│       └── images/          # 应用图标
├── cmd/
│   ├── common.sh            # 启动 / 停止 / 健康检查 / PID / 环境变量
│   ├── main                 # start / stop / status
│   ├── install_callback     # 安装后启动
│   ├── config_callback      # 改端口后重启
│   ├── upgrade_callback     # 升级后重启
│   └── uninstall_callback   # 卸载时停止进程
├── wizard/                  # 安装 / 配置 / 升级向导
├── tools/make_icons.py      # 图标生成脚本
└── .gitignore               # 忽略二进制与安装包构建产物
```

## 构建

在仓库根目录执行：

```bash
# 1. 构建 Linux x86_64 静态 musl 二进制（需安装 Rust 目标与 zigbuild，或使用对应工具链）
cargo build --release --offline --target x86_64-unknown-linux-musl

# 2. 放入 fnOS 包并打包
cp target/x86_64-unknown-linux-musl/release/bmusic-probe fnos/app/bmusic-probe
chmod 755 fnos/app/bmusic-probe
cd fnos
fnpack build --nosign -d .
```

`fnpack` 可使用 [fnOS 官方工具](https://github.com/TianFengSong/fnpack) 或系统已安装版本。生成的 `bmusic.fpk` 是未签名的本地安装包，上架公开应用中心需要使用正式签名证书。

## 安装

### 应用中心界面

在 fnOS **应用中心 → 手动安装**，选择 `bmusic.fpk`，填写端口（默认 `8772`），安装完成后桌面和应用中心会出现 bmusic 图标。

### 命令行

```bash
appcenter-cli install-fpk bmusic.fpk -e install.env -v 3
appcenter-cli list
appcenter-cli status bmusic
appcenter-cli stop bmusic
appcenter-cli start bmusic
```

> **升级 / 卸载前请备份 `/vol3/@appdata/bmusic/config.json`**：应用脚本不会删除用户数据，但 fnOS 卸载应用时可能清空 `@appdata` 下的配置和任务库。卸载前也可以先在应用里确认下载目录和 B 站登录状态，必要时重新扫码登录。

## 访问

- **桌面入口**：`http://<NAS>:5666/app/bmusic/`，通过 fnOS 统一网关以 iframe 窗口打开
- **直接访问**：`http://<NAS-IP>:8772/`
- **健康检查**：`http://<NAS-IP>:8772/healthz`

`app/ui/config` 使用 `type: iframe`、`gatewayPrefix: /app/bmusic`、`gatewaySocket: app.sock`、`url: /app/bmusic/`；进程监听 `${TRIM_APPDEST}/app.sock`，由 fnOS 网关转发 `/app/bmusic/` 请求。

## 数据位置

| 内容 | 位置 |
| --- | --- |
| 音乐文件 | 默认 `/var/apps/bmusic/shares/bmusic/music`，可在应用内修改 |
| 配置 / 登录状态 | `/vol3/@appdata/bmusic/config.json` |
| 任务数据库 | `/vol3/@appdata/bmusic/tasks.sqlite3` |
| 缓存 | `/vol3/@appdata/bmusic/cache`（默认上限 8GB） |
| 服务日志 | `/vol3/@appdata/bmusic/fnos-bmusic.log` |
| PID / 环境变量 | `/vol3/@appdata/bmusic/app.pid`、`bmusic.env` |

### 在应用里修改下载目录

打开 bmusic → 顶部「设置下载目录」，可以浏览并选择：

- 存储空间 1/2/3（`/vol1`、`/vol2`、`/vol3`）内的文件夹；
- 远程 / 外部存储（`/vol02`）；
- 默认 bmusic 共享目录（`/var/apps/bmusic/shares/bmusic/music`）。

可以在当前目录下新建文件夹；保存后配置持久化到 `config.json`，重启、升级后仍然生效。

## 卸载

在应用中心卸载会先停止 bmusic 进程。共享目录中的音乐文件不会由本应用脚本删除；但 **fnOS 可能清理应用数据目录**，因此卸载前请备份配置与任务库，或在应用内确认登录状态和下载目录。

## 常见问题

- **安装失败提示端口占用**：换一个端口重新安装，或先停掉占用该端口的应用。
- **无法登录 B 站 / Hi-Res 需要登录**：登录状态保存在 `config.json`；重新登录请在 bmusic 网页右上角操作。
- **没有 ffmpeg / 转码失败**：原生版使用 fnOS 自带的 `/usr/bin/ffmpeg`；检查系统是否被精简掉 FFmpeg。
- **内嵌窗口里不能试听**：确认安装的是 2.1.1 或更新版本。
- **旧容器仍占用端口**：本包不会操作 Docker；确认旧容器已停止或端口不同。
- **更新原生版**：替换 `app/bmusic-probe` 并提升 `manifest` 的 `version`，重新执行 `fnpack build --nosign -d .`；升级前备份 `config.json`。
