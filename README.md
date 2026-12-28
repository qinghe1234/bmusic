# bmusic

bmusic 是一个 B 站音乐搜索与下载工具：按关键词或风格发现音乐、粘贴 BV 号 / 视频链接 / 分享短链，在线试听、批量下载为 FLAC / MP3 等音频，自动匹配歌曲信息、写入标签与封面，并按歌手归档。

当前 **`main` 分支是 Rust 实现**，自带独立网页，网页、样式、脚本与插画都内嵌在可执行文件里，运行时无需 Python。原 Python 版本完整保留在 [`python` 分支](https://github.com/qinghe1234/bmusic/tree/python)。

> 请只处理你有权使用或下载的音频内容。

## 主要功能

- **发现与解析**：B 站关键词 / 风格搜索、BV 号、普通视频链接与 `b23.tv` 短链解析、分 P 选择。
- **网页体验**：全新响应式界面、在线试听与拖动进度、批量下载、SSE 实时进度、最近搜索与收藏（保存在浏览器）。
- **默认最高可用音质**：默认格式为 `flac`，始终按「FLAC 优先、码率降序」选取当前账号可用的最高档音轨；登录大会员账号后可获取 Hi-Res 无损音轨。可在网页设置中切换 MP3 / M4A / FLAC / WAV。
- **下载引擎**：并发下载、断点续传、磁盘 LRU 缓存、取消 / 重试、FFmpeg 转码、自动写入标签与封面、自定义命名、重复检测、同曲高音质升级。
- **歌曲信息匹配**：QQ 音乐、网易云音乐、iTunes 匹配，智能评分、批量识别与自动重命名。
- **任务持久化**：任务队列保存在 SQLite，服务重启后恢复未完成任务；失败或已取消的记录可单条删除，不影响磁盘上的音频文件。
- **独立部署**：原生 Axum Web 服务；提供 Docker 离线镜像包与静态独立二进制，服务器无需安装 Python。

## 快速开始

### 使用 GitHub Releases 发布包

在 [Releases](https://github.com/qinghe1234/bmusic/releases) 下载对应平台的离线包：

| 文件 | 内容 |
| --- | --- |
| `bmusic-rust-docker-linux-amd64.zip` | Linux amd64 Docker 离线镜像、`compose.yaml`、说明与许可证 |
| `bmusic-rust-docker-linux-arm64.zip` | Linux arm64 Docker 离线镜像、`compose.yaml`、说明与许可证 |
| `bmusic-rust-binary-linux-amd64.tar.gz` | Linux x86_64 静态可执行文件（musl），需系统已安装 `ffmpeg` / `ffprobe` |
| `bmusic-rust-binary-macos-arm64.tar.gz` | macOS Apple Silicon 可执行文件，需系统已安装 `ffmpeg` / `ffprobe` |

**Docker 离线包**：解压后进入包含 `image.tar` 的目录。需要 Docker 与 Docker Compose；镜像内已包含 FFmpeg，无需额外安装 Python、SQLite 或 FFmpeg。

```sh
docker load -i image.tar
docker compose up -d
curl -fsS http://127.0.0.1:8771/healthz
```

`compose.yaml` 固定使用包内镜像并设置 `pull_policy: never`，不会联网拉取其他镜像。网页默认只监听服务器本机 8771 端口；远程请使用 SSH 隧道（在客户端执行 `ssh -N -L 18771:127.0.0.1:8771 user@server` 后访问 [http://127.0.0.1:18771/](http://127.0.0.1:18771/)），或在反向代理上配置 HTTPS 与访问认证。

**独立二进制**：

```sh
tar -xzf bmusic-rust-binary-linux-amd64.tar.gz
cd bmusic-rust-binary-linux-amd64
./bmusic-probe serve
```

macOS 发布包未签名，若首次运行被系统拦截，请在「系统设置 → 隐私与安全性」中允许。

### 从源码运行

需要较新的 Rust 工具链（支持 edition 2024）以及本机安装的 `ffmpeg`、`ffprobe`。在项目根目录执行：

```sh
cargo run --locked --release -- serve
```

然后打开 [http://127.0.0.1:8771/](http://127.0.0.1:8771/)。也可以直接运行编译产物 `bmusic-probe serve --host 127.0.0.1 --port 8771`；命令行参数优先于环境变量。

### 从源码构建 Docker 镜像

```sh
docker compose up -d --build
curl -fsS http://127.0.0.1:8771/healthz
docker compose logs --tail 30 web
```

镜像内已安装 `ffmpeg`、`curl`，并暴露 `/healthz` 健康检查。Compose 默认只向服务器本机发布 8771 端口，`BMUSIC_BIND`、`BMUSIC_PORT` 控制宿主机监听地址。音乐、磁盘缓存、配置分别落在 `music`、`cache`、`settings` 三个卷；也可以把音乐卷换成宿主目录并设置 `BMUSIC_HOST_PATH` 让网页显示宿主路径。

在 Compose 中设置 `BMUSIC_MUSIC_VOLUME=/绝对路径` 可将文件保存在宿主机目录，请确保容器用户 UID `65532` 可以写入该目录。设置 `BMUSIC_HOST_PATH` 只改变任务的路径显示。

> 页面没有独立的访问认证，所有访问者共享登录状态、任务和文件。请保持默认的本机监听，远程使用 SSH 隧道，或在反向代理上配置 HTTPS 和访问认证并保留请求的 Host。停止服务使用 `docker compose down`。

## 使用网页

- 在「发现音乐」搜索关键词，或选择风格。输入单个视频链接或 BV 号会直接发起下载，多分 P 合集会先让你选集。点封面上的播放按钮可以试听，点击标题可以多选，按 `/` 聚焦搜索框。
- 右上角可以填写或清空 `SESSDATA` 管理 B 站登录状态，保存后即时生效。下载默认使用 `flac` 最高可用音质；在设置中手动选择格式后会记住你的选择。
- 「我的收藏」、最近搜索和下载偏好保存在当前浏览器。收藏不随服务器账号同步，清除浏览器站点数据会删除这些内容。
- 「下载管理」可以筛选进度、重试、取消、编辑标签、直接下载服务器上的音频，或删除失败 / 已取消的记录。批量操作栏仅在有选中项时显示。
- HTML、样式、脚本和[原创插画](ARTWORK.md)随可执行文件打包。更新 `web/` 后重新编译即可部署。

## 下载格式与音质

支持的下载格式：`mp3`、`m4a`、`flac`、`wav`、`aac`、`opus`。默认格式为 `flac`：音轨始终按 `flac 优先、码率降序` 选取当前账号可用的最高档（登录大会员可拿到 Hi-Res 无损），不指定 `format` 时直接保存无损文件。转为 FLAC 无法恢复有损音源已丢失的信息。

网页提供 MP3、M4A、FLAC、WAV。前三种支持内嵌封面，WAV 可另存封面；裸 AAC 的标签功能有限。M4A 遇到兼容的 AAC 音轨会直接封装。

同一路径的成品通过标签查重。旧文件记录了原始码率时，若新音轨的码率高出 5% 以上，会在转码成功后替换同曲文件。可用 `tag_mode` 选择文件名的 `_SQ` 或 `_HQ` 标记。

## 环境变量

| 变量 | 说明 | 默认 |
| --- | --- | --- |
| `BMUSIC_HOST` / `BMUSIC_PORT` | Web 监听地址与端口 | `127.0.0.1` / `8771` |
| `BMUSIC_OUT` | 音乐保存目录（按歌手分子目录） | `~/Music/bilibili`，容器内 `/music` |
| `BMUSIC_WORKERS` | 同时进行的下载 / 转码任务数 | `3` |
| `BMUSIC_CACHE_DIR` | 音轨缓存目录，保存断点、已下载音轨与长度记录 | 系统临时目录下的 `bmusic-cache`，容器内 `/cache` |
| `BMUSIC_CACHE_MAX` | 缓存上限（字节），下载完成后按最近使用时间清理，设为 0 停用 | 本机 1 GiB，Compose 8 GiB |
| `BMUSIC_CONFIG` | 配置文件路径（保存 `sessdata`、格式与命名设置） | 可执行文件同目录，其次 `~/.config/bmusic/config.json` |
| `BMUSIC_DB` | Web 任务 SQLite 文件路径 | 本机 `~/.local/share/bmusic/tasks.sqlite3`；显式设置 `BMUSIC_CONFIG` 后默认放在该配置文件旁，容器内 `/data/tasks.sqlite3` |
| `BILI_SESSDATA` | B 站登录 Cookie 值，设置了则以它为准 | 空（匿名） |
| `BMUSIC_HOST_PATH` | 容器内 `/music` 对应的宿主机路径，用于网页显示「宿主路径」 | 空 |

未设置 `BILI_SESSDATA` 时，网页右上角可填写或清空 `SESSDATA`。配置文件包含登录信息，请勿分享；登录凭据不包含在任何发布包中。

## 实时进度与任务恢复

下载管理和首页最近下载共用一条 SSE 连接。下载进度按实际收到的字节计算，采样后显示速度和预计剩余时间；转码进度按 FFmpeg 已处理的音频时长单独计算。时长未知时显示活动条，处理成功后显示已完成。页面连接时先读取完整快照，之后接收任务变化；连接中断时暂时改用定时刷新，重新连接后自动同步。

使用 Nginx 反向代理时，请为 `/api/tasks/events` 关闭响应缓冲和缓存（`proxy_buffering off;`、`proxy_cache off;`），读取超时建议设为 60 秒或更长。服务空闲时每 15 秒发送一次心跳。

- 排队、解析、下载和转码中的任务会重新入队，沿用原来的格式、标签、封面和命名设置。当前登录账号有权限且缓存仍在时，可以复用下载断点或完整音轨。中断的转码从头执行。
- 完成、失败和已取消的记录会保留。失败和已取消的任务需要手动点「重试」；也可以点「删除」只移除这条记录，不会删除已生成的音频文件。已确认的取消请求不会在重启时恢复下载。
- 「清空已结束」会永久删除已结束的队列记录，保留音频文件。旧版 Python 版仅存在内存中的任务不会自动导入；网页上次的下载参数随任务保存，登录凭据仍由单独的配置文件或环境变量管理。
- 同一任务数据库只供一个 Web 服务调度。SQLite 使用 WAL 模式，建议将数据库放在本地磁盘，音乐目录可单独挂载。迁移时先停止服务，再备份配置与整个数据库目录，保持输出和缓存路径一致。
- Docker Compose 复用 `settings` 卷保存配置和任务库；从旧版更新时保留 `settings`、`music`、`cache` 三个卷，避免运行 `docker compose down -v`。

## 命令行

构建后可直接使用 `target/release/bmusic-probe`：

```sh
./target/release/bmusic-probe serve

# 搜索、视频信息、歌曲信息匹配与标签读取
./target/release/bmusic-probe search "Rust 编程入门" -n 3
./target/release/bmusic-probe video BV1hp4y1k7SV -P 2
./target/release/bmusic-probe lookup "雨夜" --seconds 279
./target/release/bmusic-probe lookup "雨夜" --seconds 279 --sdk
./target/release/bmusic-probe tags "/path/to/song.flac"

# 直接下载：BV 号 / 视频链接 / 分享文本或 b23.tv 短链，可一次给多个目标
./target/release/bmusic-probe download BV1GQSNz2EBj -f mp3
./target/release/bmusic-probe download "【分享】 https://b23.tv/hKcawQu" -f flac -P 1 -o ~/Music/bilibili
```

`tags` 用 Lofty 只读检查本地音频的标签、图片数量、时长和码率。`serve` 子命令启动 Web 服务。

`download` 子命令与网页使用同一条流水线：音轨选择、无损优先、信息匹配（QQ 音乐 / 网易云 / iTunes）、猜歌名与歌手、标签与封面写入、`_SQ` / `_HQ` 标记、按歌手分目录、同视频查重与同歌高音质升级。它不需要启动 Web 服务，也不需要浏览器：

- `-f, --format`：`flac`（默认，保留最高音质）、`mp3`、`m4a`、`wav`、`aac`、`opus`。
- `-o, --out`：指定保存目录，默认取 `BMUSIC_OUT` 或 `~/Music/bilibili`。
- `-P, --part`：分 P 序号，优先于链接里的 `?p=`；多个目标时全部使用该分 P。
- 读取 `BILI_SESSDATA`（或配置里的登录会话）获取大会员音轨；进度输出到 stderr，结果以 JSON 输出到 stdout；任一目标失败时退出码为 1，批量模式下其余目标仍会继续。
- 下载行为（命名模板、`subdir`、`tag_mode`、`save_cover`、`auto_guess`）沿用配置文件里的命名设置，可在网页的「命名设置」里修改。

## HTTP 接口

| 接口 | 用途 |
| --- | --- |
| `GET /`、`/index.html` | 网页（编译时内嵌） |
| `GET /healthz` | 健康检查，返回 `{"status":"ok"}` |
| `GET /api/search?q=&order=&page=` | B 站关键词搜索 |
| `GET /api/resolve?url=` | 解析 BV 号 / 视频链接 / 短链接，返回视频信息与分 P |
| `GET /api/pages?bvid=` | 分 P 列表 |
| `GET /api/preview?bvid=&part=&q=` | 选择音轨并返回试听地址 |
| `GET /api/stream?bvid=&cid=&q=` | 音轨转发（支持 `Range`，命中磁盘缓存则直接读本地） |
| `GET /api/img?url=&w=` | 图片代理（B 站图床支持按宽度生成缩略图） |
| `GET /api/tasks` | 任务列表、输出目录；数据库写入异常时返回 `storage_error` |
| `GET /api/tasks/events` | SSE 事件流：`snapshot` 完整任务列表、`upsert` 新增或更新任务、`progress` 进度（`id`、`percent`、`got`、`total`） |
| `GET /api/file?id=` | 以附件形式下载已完成任务的音频文件 |
| `GET /api/lookup` | 按任务 / 标题 / 歌手 / 时长联网匹配真实歌曲信息 |
| `GET /api/guess?title=` | 从标题猜测歌名与歌手 |
| `GET /api/cover?id=` | 提取任务文件内嵌封面 |
| `GET /api/config` | 输出目录、命名设置、登录状态 |
| `POST /api/login` | `{"sessdata":"..."}`，空字符串表示退出登录 |
| `POST /api/download` | `{"items":[{"bvid","part","title","author"}],"format":"flac",...命名参数}` |
| `POST /api/retag` | `{"id","artist","title","album","cover_url"}` 修改标签并按新信息改名 |
| `POST /api/autorename` | `{"ids":[],"apply":true,"scan":true}` 批量联网识别并改名（含扫描输出目录） |
| `POST /api/reveal` / `POST /api/open-dir` | 桌面环境打开文件 / 目录；无桌面环境返回路径提示 |
| `POST /api/task` | `{"id":"任务 ID","action":"cancel"}` 取消任务，`retry` 重试失败或取消的任务，`delete` 只删除失败或已取消的任务记录 |
| `POST /api/clear` | 清除已完成、失败和已取消的任务记录，保留文件 |

## 项目结构

```text
src/            Rust 后端：B 站接口、下载缓存、转码、命名、信息匹配、任务与 Web
web/            编译时内嵌的网页、样式、脚本与插画
ARTWORK.md      原创插画说明
Cargo.toml      Rust 项目配置
Dockerfile      Docker 镜像（含 FFmpeg）
compose.yaml    Docker Compose 部署
```

## 分支与发布

| 分支 / 标签 | 说明 |
| --- | --- |
| `main` | Rust 版，当前主版本 |
| [`python`](https://github.com/qinghe1234/bmusic/tree/python) | 原 Python 版，保留旧版代码与文档 |
| [`v2.0.0-rust`](https://github.com/qinghe1234/bmusic/releases/tag/v2.0.0-rust) | Rust 版发布，附带 Docker 离线包与独立二进制 |

## 开发与离线检查

```sh
cargo test --locked --offline
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
```

测试使用临时目录和回环 HTTP 服务。安装 FFmpeg 和 ffprobe 后，可用本地静音样本验证转码、标签、封面、查重、升级和浏览器下载；测试不会访问真实媒体地址。

## 许可

项目遵循仓库中的 [LICENSE](LICENSE)。插画与美术资源说明见 [ARTWORK.md](ARTWORK.md)。原 Python 版说明与文档请查看 [`python` 分支](https://github.com/qinghe1234/bmusic/tree/python)。
