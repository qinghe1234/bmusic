# bmusic · B 站音乐搜索 & 下载

搜索 B 站视频 → 抽离音轨 → 转成 FLAC / MP3 / M4A / WAV，自动写标签 + 嵌入封面 + 智能匹配歌曲信息。

**Rust + Axum，单二进制内嵌网页**。支持扫码登录、自动选择最高可用音质、视频预览、完整 MP4 下载、断点续传、SQLite 任务持久化与 SSE 实时进度。

<p align="center">
  <img src="docs/screens/ui-1440.jpg" alt="bmusic Rust 版界面" width="880">
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/Rust-2024-orange.svg?logo=rust&logoColor=white" alt="Rust 2024">
  <img src="https://img.shields.io/badge/%E9%9F%B3%E8%B4%A8-FLAC%20%E4%BC%98%E5%85%88-brightgreen.svg" alt="FLAC 优先">
  <img src="https://img.shields.io/badge/Docker-%E6%94%AF%E6%8C%81-2496ED.svg?logo=docker&logoColor=white" alt="Docker 支持">
  <img src="https://img.shields.io/badge/%E9%83%A8%E7%BD%B2-%E5%8D%95%E4%BA%8C%E8%BF%9B%E5%88%B6-important.svg" alt="单二进制部署">
</p>

### 能干什么

- **搜歌** —— 输入歌名 / 关键词，或挑一个风格，直接出 B 站视频卡片，点一下就开始下
- **粘链接** —— B 站视频链接、APP 分享文案、`BV` 号、`b23.tv` 短链都能认；多分 P 合集自动弹选集
- **在线试听** —— 卡片上的 ▶ 直接听，透传 Range 可拖动进度条，命中缓存直接读本地
- **默认最高音质**。`auto` 根据本次登录会话返回的音轨选择，优先无损，其次按码率降序。实际音质受账号权限和视频本身限制。
- **自动核对信息** —— 从 QQ 音乐 / 网易云 / iTunes 反查真正的歌名、歌手、专辑、封面，按 UP 主 + 合集名 + 时长打分筛选
- **转码 + 标签 + 封面** —— mp3 / flac / m4a / wav / aac / opus，标签齐全、封面嵌进文件，支持改标签与批量自动改名
- **按歌手归档** —— `歌手/歌手 - 歌名_HQ.flac`，命名模板可调；同名查重，音质更好才替换
- **实时进度 + 任务恢复** —— SSE 推送速度 / 预计剩余 / 转码进度；任务存 SQLite，重启续传，失败或取消的记录可单条删除
- **部署省心** —— 原生 Axum Web 服务，网页 / 样式 / 脚本 / 原创插画全部内嵌；提供 Docker 离线包与独立二进制，运行时无需 Python

```text
bmusic/
├── src/
│   ├── bili.rs        B 站接口（WBI 签名、搜索、分 P、音轨、登录会话）
│   ├── media.rs       磁盘缓存、Range 转发、断点续传、短链 / 图片代理
│   ├── convert.rs     FFmpeg 封装（转码 / 写标签 / 嵌封面 / 读标签）
│   ├── naming.rs      命名模板与歌手目录规则
│   ├── lookup.rs      跨平台歌曲信息匹配（QQ 音乐 / 网易云 / iTunes）
│   ├── ranking.rs     候选歌曲智能评分
│   ├── tasks.rs       下载编排（解析 → 匹配 → 下载 → 转码 → 查重 → 归档）
│   ├── task_store.rs  SQLite 任务持久化与重启恢复
│   ├── web.rs         Axum 路由、SSE 事件流与静态资源内嵌
│   ├── config.rs      配置文件、输出目录与登录状态
│   ├── util.rs        文件名清洗、文本归一化等小工具
│   └── main.rs        命令行入口（serve / search / video / lookup / tags / download）
├── web/               网页、样式、脚本与原创插画（编译时内嵌）
├── docs/screens/      界面截图
├── Cargo.toml  Cargo.lock
├── Dockerfile  compose.yaml  .dockerignore
├── ARTWORK.md         原创插画说明
└── README.md  LICENSE
```

> 原 Python 版完整保留在 [`python` 分支](https://github.com/qinghe1234/bmusic/tree/python)。当前 `main` 分支为 Rust 版。

---

## 📦 fnOS 原生应用（飞牛 NAS）

提供 fnOS 应用中心可安装的 `.fpk` 包，**原生运行、无需 Docker**，并支持在应用内修改下载目录：

- 源码与打包说明：[`fnos/README.md`](fnos/README.md)（当前版本 `2.1.6`）
- 平台：fnOS x86_64；使用 fnOS 自带的 FFmpeg；仅通过 fnOS 统一网关以 iframe 窗口内嵌打开，不开放独立 TCP 端口
- 2.1.5 起支持在应用内选择 fnOS「应用设置 → 可访问文件」中授权的目录
- 2.1.6 修复异常退出、健康检查超时或 `app.pid` 丢失后残留 `bmusic-probe` 进程占用任务数据库（SQLite 锁）导致无法再次启用的问题
- 安装包：可在 fnOS 应用中心安装，或按 [`fnos/README.md`](fnos/README.md) 自行签名构建；历史版本见 [`v2.1.1-fnos`](https://github.com/qinghe1234/bmusic/releases/tag/v2.1.1-fnos)

> 安装或升级前请先备份 `/vol3/@appdata/bmusic/config.json`；fnOS 卸载应用时可能清空应用数据目录。

---

## 🚀 用 Docker 跑（推荐）

### 离线发布包

到 [Releases](https://github.com/qinghe1234/bmusic/releases) 下载对应平台的压缩包：

| 文件 | 内容 |
| --- | --- |
| `bmusic-rust-docker-linux-amd64.zip` | Linux amd64 Docker 离线镜像、`compose.yaml`、说明与许可证 |
| `bmusic-rust-docker-linux-arm64.zip` | Linux arm64 Docker 离线镜像、`compose.yaml`、说明与许可证 |
| `bmusic-rust-binary-linux-amd64.tar.gz` | Linux x86_64 静态可执行文件（musl），需系统已有 `ffmpeg` / `ffprobe` |
| `bmusic-rust-binary-macos-arm64.tar.gz` | macOS Apple Silicon 可执行文件，需系统已有 `ffmpeg` / `ffprobe` |

解压后进入含 `image.tar` 的目录，两条命令起服务（镜像内已含 FFmpeg，无需安装 Python / SQLite / FFmpeg）：

```bash
docker load -i image.tar
docker compose up -d
curl -fsS http://127.0.0.1:8771/healthz
```

离线包的 `compose.yaml` 固定使用包内镜像并设了 `pull_policy: never`，不会联网拉别的镜像。

### 从源码构建

装好 Docker 后，在项目根目录：

```bash
docker compose up -d --build  # 构建 + 启动
open http://127.0.0.1:8771/   # 本机浏览器打开；服务器上换成 SSH 隧道
docker compose logs --tail 30 web
```

默认只监听服务器本机 `127.0.0.1:8771`。想从自己电脑访问服务器：

```bash
ssh -N -L 18771:127.0.0.1:8771 user@server
# 然后在本地打开 http://127.0.0.1:18771/
```

`BMUSIC_BIND`、`BMUSIC_PORT` 控制宿主机监听地址。**页面没有独立访问认证**，所有访问者共享登录状态、任务和文件；远程请用 SSH 隧道，或在反向代理上配 HTTPS 与访问认证。

### 卷与目录

| 容器内路径 | 内容 | Compose 卷 |
| --- | --- | --- |
| `/music` | 下好的歌，按歌手分子目录 | `music` |
| `/cache` | 音轨磁盘缓存、断点与长度记录，自动 LRU 清理 | `cache` |
| `/data` | `config.json`（登录态、格式、命名设置）与 `tasks.sqlite3` 任务库 | `settings` |

- 想把歌直接落到宿主机目录：设 `BMUSIC_MUSIC_VOLUME=/绝对路径`，并确保容器用户 UID `65532` 可写入。
- 想显示宿主机真实路径：设 `BMUSIC_HOST_PATH=/你的/音乐/路径`（只影响任务里的「宿主路径」显示）。
- **升级 / 重启不要加 `-v`**：`docker compose down` 后再 `up -d` 即可，三个卷里的歌、缓存、登录态和任务都在。

可以通过网页或服务器配置登录。

- 点击网页右上角头像，用哔哩哔哩 App 扫描二维码并在手机确认。若二维码过期，点击「刷新二维码」。也可展开「使用 SESSDATA 登录」。验证通过后会话保存在服务器配置中，该服务器的所有访问者共用此账号。
- 或启动时给环境变量 `-e BILI_SESSDATA=xxxx%2C...`

> 环境变量优先级高于配置文件。设了 `BILI_SESSDATA` 之后，网页里再登录会以环境变量为准；想用网页登录就别传这个变量。登录凭据不在任何发布包里。

---

## 🎧 网页怎么用

- **发现音乐** —— 搜关键词或点风格卡片；粘贴单个视频链接 / BV 号会直接发起下载，多分 P 合集先让你选集。封面上的 ▶ 可以试听，点标题多选，按 `/` 聚焦搜索框。
- **下载格式**。升级后首次打开网页默认选「最高音质」，之后会记住手选的 MP3、FLAC、M4A 或 WAV。下载管理显示实际文件格式与来源音质。
- **视频预览**。点封面播放键显示视频小窗，可全屏、收起，点击底部播放器封面可再次展开。预览优先使用浏览器兼容的音视频轨道，预览音质不决定保存音质。
- **同时下载视频**。在搜索框下方或批量选择栏勾选。每个选中的分 P 生成一条音频任务和一条独立 MP4 任务。视频和音轨由 FFmpeg 合并，不重新编码。MP4 保存在 `BMUSIC_OUT/视频/`，容器内为 `/music/视频/`。各任务可单独取消与重试。部分浏览器不支持 HEVC、杜比或 FLAC 音轨，可下载后用兼容的播放器播放。
- **清除失败和取消记录**。仅在存在对应记录时显示。一键清除全部失败及已取消记录，保留完成和进行中的任务及磁盘文件。
- **下载管理** —— 可按状态筛选、重试、取消、改标签、直接把服务器上的音频下载到本机；失败或已取消的记录可单条删除（不影响已生成的音频）。批量操作栏仅在有选中项时出现。
- **我的收藏** —— 收藏、最近搜索和界面偏好保存在当前浏览器（`localStorage`），不随服务器账号同步；清除站点数据会清掉它们。

---

## 🎚️ 音质与格式

| 项目 | 行为 |
| --- | --- |
| 默认格式 | `auto` 优先保留原编码。FLAC 保存为 FLAC，AAC 或 E-AC-3 封装为 M4A，Opus 保存为 Opus |
| 音轨选择 | 仅从当前账号可用的音轨中选取，优先无损，同类取码率高的。预览接口的 `q` 可指定试听音轨 |
| 登录与 Hi-Res | 右上角扫码或手动登录。只有上游实际提供无损音轨时才能获取无损音源 |
| 支持格式 | `mp3`、`m4a`、`flac`、`wav`、`aac`、`opus`（网页提供前四种） |
| 转码参数 | mp3: LAME 320k；m4a: AAC + faststart；flac: level 8；wav: PCM s16le；aac: ADTS；opus: libopus 192k |
| 标签与封面 | 匹配到歌曲信息后写入歌名 / 歌手 / 专辑 / 封面；歌名含「纯音乐 / 伴奏」不强行匹配；M4A 兼容 AAC 时直接封装，改标签用 `-c copy` |
| 命名与查重 | 模板可调，默认按歌手分目录；旧文件记录了原始码率时，新音轨码率高出 5% 以上会在转码后替换同曲 |
| 高音质标记 | `tag_mode` 选择文件名里的 `_SQ` / `_HQ` 标记 |

---

## 📡 实时进度与任务恢复

- 下载管理和首页共用一条 SSE 连接：下载进度按实际收到的字节算，采样后显示速度和预计剩余；转码进度按 FFmpeg 已处理的时长算。连接时先读完整快照，之后收任务变化；断线时暂用定时刷新，重连后自动同步。
- 排队、解析、下载和转码中的任务会重新入队，沿用原来的格式、标签、封面和命名设置。当前账号有权限且缓存还在时可以复用断点或完整音轨；中断的转码从头执行。
- 完成、失败和已取消的记录会保留；失败和已取消需手动点「重试」。已确认的取消请求不会在重启时恢复下载。「清空已结束」永久删除已结束的队列记录，保留音频文件。
- 旧版 Python 版仅存在内存里的任务不会自动导入；登录凭据仍由单独的配置文件或环境变量管理。同一任务数据库只供一个 Web 服务调度（WAL 模式），建议放本地磁盘；迁移时先停服务，备份配置与整个数据库目录。
- 用 Nginx 反代时，请为 `/api/tasks/events` 关闭缓冲与缓存（`proxy_buffering off;`、`proxy_cache off;`），读超时设 60 秒或更长；服务空闲时每 15 秒发一次心跳。

---

## 🖥️ 命令行

需要较新的 Rust 工具链（edition 2024）以及本机的 `ffmpeg` / `ffprobe`。在项目根目录：

```bash
cargo run --locked --release -- serve   # 启动 Web 服务，然后打开 http://127.0.0.1:8771/
```

编译后的 `target/release/bmusic-probe` 可以直接用：

```bash
./target/release/bmusic-probe serve

# 搜索 / 视频信息 / 歌曲信息匹配 / 标签读取
./target/release/bmusic-probe search "Rust 编程入门" -n 3
./target/release/bmusic-probe video BV1hp4y1k7SV -P 2
./target/release/bmusic-probe lookup "雨夜" --seconds 279
./target/release/bmusic-probe lookup "雨夜" --seconds 279 --sdk
./target/release/bmusic-probe tags "/path/to/song.flac"

# 直接下载：BV 号 / 视频链接 / 分享文本或 b23.tv 短链，可一次给多个目标
./target/release/bmusic-probe download BV1GQSNz2EBj -f mp3
./target/release/bmusic-probe download "【分享】 https://b23.tv/hKcawQu" -f flac -P 1 -o ~/Music/bilibili
```

`download` 和网页走同一条流水线：音轨选择、无损优先、信息匹配、猜歌名歌手、标签与封面、`_SQ` / `_HQ`、按歌手分目录、同视频查重与同歌高音质升级。不需要启动 Web 服务或浏览器。

| 参数 | 作用 |
| --- | --- |
| `-f, --format` | `auto`（默认）、`flac`、`mp3`、`m4a`、`wav`、`aac`、`opus` |
| `-o, --out` | 保存目录；默认取 `BMUSIC_OUT` 或 `~/Music/bilibili` |
| `-P, --part` | 分 P 序号，优先于链接里的 `?p=`；多目标时全部用该分 P |

进度输出到 stderr，结果以 JSON 输出到 stdout；任一目标失败时退出码为 1，批量模式其余目标仍继续。命名相关行为（模板、`subdir`、`tag_mode`、`save_cover`、`auto_guess`）沿用配置文件，可在网页「命名设置」中改。

---

## ⚙️ 环境变量

| 变量 | 说明 | 默认 |
| --- | --- | --- |
| `BMUSIC_HOST` / `BMUSIC_PORT` | Web 监听地址与端口 | `127.0.0.1` / `8771` |
| `BMUSIC_OUT` | 音乐保存目录（按歌手分子目录） | `~/Music/bilibili`，容器内 `/music` |
| `BMUSIC_WORKERS` | 同时进行的下载 / 转码任务数 | `3` |
| `BMUSIC_CACHE_DIR` | 音轨缓存目录，保存断点、已下载音轨与长度记录 | 系统临时目录下的 `bmusic-cache`，容器内 `/cache` |
| `BMUSIC_CACHE_MAX` | 缓存上限（字节），下载完成后按最近使用时间清理，设为 0 停用 | 本机 1 GiB，Compose 8 GiB |
| `BMUSIC_CONFIG` | 配置文件路径（保存 `sessdata`、格式与命名设置） | 可执行文件同目录，其次 `~/.config/bmusic/config.json` |
| `BMUSIC_DB` | Web 任务 SQLite 文件路径 | 本机 `~/.local/share/bmusic/tasks.sqlite3`；显式设置 `BMUSIC_CONFIG` 后默认放该配置文件旁；容器内 `/data/tasks.sqlite3` |
| `BILI_SESSDATA` | B 站登录 Cookie 值，设置了则以它为准 | 空（匿名） |
| `BMUSIC_HOST_PATH` | 容器内 `/music` 对应的宿主机路径，用于网页显示「宿主路径」 | 空 |

命令行参数优先于环境变量；环境变量优先于配置文件。

---

## 🔌 HTTP 接口

<details>
<summary><b>展开接口列表</b></summary>

| 接口 | 用途 |
| --- | --- |
| `GET /`、`/index.html` | 网页（编译时内嵌） |
| `GET /healthz` | 健康检查，返回 `{"status":"ok"}` |
| `GET /api/search?q=&order=&page=` | B 站关键词搜索 |
| `GET /api/resolve?url=` | 解析 BV 号 / 视频链接 / 短链，返回视频信息与分 P |
| `GET /api/pages?bvid=` | 分 P 列表 |
| `GET /api/preview?bvid=&part=&q=` | 返回 `src` 试听地址和可选的 `video_src` 画面地址 |
| `GET /api/stream?bvid=&cid=&kind=video` | 视频轨转发，支持 Range |
| `GET /api/stream?bvid=&cid=&q=` | 音轨转发（支持 `Range`；命中磁盘缓存直接读本地） |
| `GET /api/img?url=&w=` | 图片代理（B 站图床支持按宽度生成缩略图） |
| `GET /api/tasks` | 任务列表、输出目录；数据库写入异常时返回 `storage_error` |
| `GET /api/tasks/events` | SSE：`snapshot` 完整任务列表、`upsert` 新增或更新、`progress` 进度（`id`、`percent`、`got`、`total`） |
| `GET /api/file?id=` | 以附件形式下载已完成任务的音频 |
| `GET /api/lookup` | 按任务 / 标题 / 歌手 / 时长联网匹配真实歌曲信息 |
| `GET /api/guess?title=` | 从标题猜测歌名与歌手 |
| `GET /api/cover?id=` | 提取任务文件内嵌封面 |
| `GET /api/config` | 输出目录、命名设置、登录状态 |
| `POST /api/login` | `{"sessdata":"..."}`，空字符串表示退出登录 |
| `POST /api/login/qr` | `{"action":"generate"}` 返回二维码和临时会话，`{"action":"poll","session":"..."}` 查询扫码状态 |
| `POST /api/download` | `{"items":[{"bvid":"...","part":1}],"format":"auto","save_video":true}`，默认只保存音频 |
| `POST /api/clear-failed` | 清除失败及已取消的记录，返回 `removed` 数量 |
| `POST /api/retag` | `{"id","artist","title","album","cover_url"}` 改标签并按新信息改名 |
| `POST /api/autorename` | `{"ids":[],"apply":true,"scan":true}` 批量联网识别并改名（含扫描输出目录） |
| `POST /api/reveal` / `POST /api/open-dir` | 桌面环境打开文件 / 目录；无桌面环境返回路径提示 |
| `POST /api/task` | `{"id":"任务 ID","action":"cancel"}`；`action` 支持 `cancel`、`retry`（失败或取消的任务）、`delete`（只删失败或已取消的记录） |
| `POST /api/clear` | 清除已完成、失败和已取消的任务记录，保留文件 |

</details>

---

## 🧰 开发与离线检查

```bash
cargo test --locked --offline
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
```

测试使用临时目录和回环 HTTP 服务。安装 FFmpeg 和 ffprobe 后，可用本地静音样本验证转码、标签、封面、查重、升级和浏览器下载；测试不会访问真实媒体地址。

---

## ❓ FAQ

**为什么选了最高音质却得到 M4A？**

该视频可能只提供 AAC 或杜比音轨。自动模式保留原编码，避免二次有损压缩。手动转成 FLAC 也无法恢复源音频中已经丢失的信息。

**网页打不开 / 别人也能访问 / 安全吗？**  
默认只监听 `127.0.0.1:8771`。远程访问用 SSH 隧道，或在反向代理上加 HTTPS 和访问认证并保留请求的 Host。页面没有独立访问认证，请勿直接暴露公网；`SESSDATA` 存在配置文件里，别分享配置文件。

**更新或重启 Docker 会丢配置、任务和歌吗？**  
不会——只要保留 `music`、`cache`、`settings` 三个卷，且别执行 `docker compose down -v`。迁移时先停服务，备份整个数据库目录和配置文件。

**任务重启后还在吗？删除记录会删音频吗？**  
排队、解析、下载、转码中的任务会重新入队；完成、失败和已取消的记录保留，失败或取消需手动重试。删除失败 / 取消记录或「清空已结束」只动队列，不删磁盘上的音频。

**旧 Python 版的配置 / 任务能直接用吗？**  
旧版仅存在于内存的任务不会自动导入；配置文件里的 `sessdata`、格式与命名设置在挂载到新容器后会被读取。旧版 Python 代码与文档都在 [`python` 分支](https://github.com/qinghe1234/bmusic/tree/python)。

**为什么预览是音质不对 / 没有 Hi-Res？**  
音轨按当前账号权限选择：未登录或普通账号拿不到会员 Hi-Res，需要大会员账号的 `SESSDATA`；FLAC 优先、码率降序始终生效。

---

## 🌿 分支与发布

| 分支 / 标签 | 说明 |
| --- | --- |
| `main` | Rust 版，当前主版本 |
| [`python`](https://github.com/qinghe1234/bmusic/tree/python) | 原 Python 版，保留旧代码、文档与技能说明 |
| [`v2.0.0-rust`](https://github.com/qinghe1234/bmusic/releases/tag/v2.0.0-rust) | Rust 版首个发布，附带 Docker 与独立二进制离线包 |

---

## 📄 许可

项目遵循 [LICENSE](LICENSE)，原创插画与美术资源说明见 [ARTWORK.md](ARTWORK.md)。

> 请只处理你有权使用或下载的音频内容。
