# bmusic · Docker 运行与挂载手册

一个容器搞定：Python 后端 + 单页前端 + ffmpeg 转码，**只需要两个挂载目录**。
这份文档把「挂哪两个目录、怎么写路径、权限怎么处理、出问题怎么查」一次讲清楚。

---

## 一、它是怎么跑起来的

```
宿主机                                   容器 bmusic:1.0.1
┌──────────────────────────┐            ┌─────────────────────────────┐
│ $MUSIC_DIR               │──── bind ──│ /music   下载的歌曲落这里    │
│   └─ 周杰伦/*.mp3        │            │          按歌手分子目录      │
│                          │            │                             │
│ $DATA_DIR                │──── bind ──│ /data    config.json        │
│   └─ config.json         │            │          SESSDATA + 命名设置 │
│                          │            │                             │
│ $BMUSIC_PORT (8770)      │──── 端口 ───│ 0.0.0.0:8770  网页 + API     │
└──────────────────────────┘            └─────────────────────────────┘
```

- 镜像基于 `alpine` + `apk add python3 ffmpeg`，约 **180 MB**
- 项目**零第三方 Python 依赖**，不需要 pip install，不需要联网装包
- 容器内以 **root** 运行（要能写挂载目录），只对外暴露一个 HTTP 端口

---

## 二、目录挂载（重点）

### 2.1 必须挂的两个目录

| 容器内路径 | 用途 | 不挂会怎样 | 建议 |
|---|---|---|---|
| `/music` | 下载的歌曲、封面 jpg | 写进容器匿名卷，`docker rm` 后**全部丢失** | 挂宿主机上空间大的盘 |
| `/data` | `config.json`：SESSDATA 登录态 + 命名设置 | 同上，而且每次重建容器都要重新登录 | 挂个小目录即可（几百字节） |

两个都在 Dockerfile 里声明了 `VOLUME`，所以**即使你忘了 `-v`，容器也能启动**——
但数据会落在 `/var/lib/docker/volumes/` 下的匿名卷里，很难找。务必显式挂。

### 2.2 compose 里怎么写路径

```yaml
volumes:
  - "${MUSIC_DIR:-./music}:/music"
  - "${DATA_DIR:-./data}:/data"
```

`MUSIC_DIR` / `DATA_DIR` 两种写法都可以：

| 写法 | 实际含义 | 适合 |
|---|---|---|
| `./music` | 相对 **compose 文件所在目录** | 本地试玩 |
| `/Volumes/12tb/music/无损` | macOS 外接盘绝对路径 | Mac |
| `/volume1/music/bmusic` | 群晖 | 群晖 |
| `/mnt/music` | 飞牛 fnOS | fnOS |

> macOS 用绝对路径时，**必须在 Docker Desktop → Settings → Resources → File sharing 里把那个盘加进去**，否则挂载是空目录。

### 2.3 `BMUSIC_HOST_PATH` 是干什么的

网页上每首歌有 📋「复制路径」。容器里它只知道 `/music/周杰伦/晴天.mp3`，
这个路径**在宿主机上不存在**，粘到 Finder 里打不开。

所以设一个映射：

```bash
BMUSIC_HOST_PATH=/mnt/music
```

之后复制出来的是 `/mnt/music/周杰伦/晴天.mp3` —— 宿主机真实路径。
留空也能用，只是复制到的是容器内路径（有提示，不影响下载）。

### 2.4 权限与属主

实测行为（v1.0.1 起）：

| 对象 | 权限 | 属主 |
|---|---|---|
| 歌曲文件 `*.mp3` / `*.flac` | `644` | 容器运行用户（默认 root） |
| 歌手目录 | `755` | 同上 |
| `cover.jpg` | `644` | 同上 |
| `config.json`（含 SESSDATA） | `600` | 同上 |

> v1.0.1 之前是 `700`，某些 NAS 上会导致媒体库（Navidrome、飞牛影视等）以别的用户扫不到文件。
> 现在下载完成后会显式 `chmod 644`，目录 `chmod 755`，不受宿主机 umask 影响。
> **老文件需要手动刷一次**：
> ```bash
> docker exec bmusic sh -c 'chmod -R a+rX /music'
> ```

**想让文件属主是普通用户（比如 1000:1000）**，两种办法：

```bash
# 办法 A：compose 里指定运行用户（/music 和 /data 必须对该 uid 可写）
services:
  bmusic:
    user: "1000:1000"
```

```bash
# 办法 B：事后改属主（容器是 root，能改）
docker exec bmusic chown -R 1000:1000 /music /data
```

> 改了 `user:` 之后容器不是 root 了，`/data` 里已有的 `config.json` 若属主不对会读不到，先 chown 再改。

### 2.5 容量要留多少

| 格式 | 单首（4 分钟左右） | 1000 首 |
|---|---|---|
| MP3 320k | ≈ 10 MB | ≈ 10 GB |
| M4A / AAC | ≈ 8 MB | ≈ 8 GB |
| FLAC 无损 | ≈ 30–50 MB | ≈ 40 GB |

---

## 三、`.env` 全参数

复制一份再改：`cp .env.example .env`

| 变量 | 默认 | 说明 |
|---|---|---|
| `BMUSIC_PORT` | `8770` | **宿主机**端口。撞端口改这个，容器内始终 8770 |
| `MUSIC_DIR` | `./music` | 下载目录，相对路径基于 compose 文件位置 |
| `DATA_DIR` | `./data` | 配置目录（SESSDATA、命名规则） |
| `BMUSIC_WORKERS` | `3` | 同时下载几个。B 站有风控，**别超过 3**；内存 2G 的 NAS 建议 `1`~`2` |
| `BILI_SESSDATA` | 空 | 填了就固定用这个登录态；留空则在网页点「未登录」按钮填 |
| `BMUSIC_HOST_PATH` | 空 | 容器 `/music` 对应的宿主机路径，影响「复制路径」 |
| `TZ` | `Asia/Shanghai` | 容器时区，影响日志时间和文件名无关 |
| `CONTAINER_NAME` | `bmusic` | 同机跑多份实例时改，避免重名 |

容器内还有几个由镜像固定的：`BMUSIC_HOST=0.0.0.0`、`BMUSIC_PORT=8770`、`BMUSIC_OUT=/music`、`BMUSIC_CONFIG=/data/config.json`。

---

## 四、三种启动方式

### A. compose（推荐）

```bash
cd ~/bmusic
cp .env.example .env      # 第一次
vim .env                  # 改 MUSIC_DIR / BMUSIC_PORT
docker compose up -d --build
```

或者用现成脚本（会检查 docker、自动生成 .env、等健康检查通过再打印地址）：

```bash
./start.sh      # 启动
./stop.sh       # 停止（数据不丢）
```

### B. 纯 docker run（不用 compose）

```bash
docker build -t bmusic:1.0.1 .

docker run -d \
  --name bmusic \
  --restart unless-stopped \
  -p 8770:8770 \
  -v /Volumes/12tb/music/无损:/music \
  -v ~/bmusic-data:/data \
  -e BMUSIC_WORKERS=3 \
  -e BMUSIC_HOST_PATH=/Volumes/12tb/music/无损 \
  -e TZ=Asia/Shanghai \
  bmusic:1.0.1
```

### C. NAS / 图形界面（群晖、威联通、飞牛）

界面上照这张表填即可：

| 界面项 | 填什么 |
|---|---|
| 镜像 | `bmusic:1.0.1`（先在该机器上 `docker build` 出来） |
| 容器名 | `bmusic` |
| 端口映射 | 本地 `8770` → 容器 `8770`（TCP） |
| 存储/文件夹 1 | 宿主机 `/volume1/music/bmusic` → 容器 `/music`（读写） |
| 存储/文件夹 2 | 宿主机 `/volume1/docker/bmusic/data` → 容器 `/data`（读写） |
| 环境变量 | `BMUSIC_WORKERS=3`、`BMUSIC_HOST_PATH=<上面那个 music 路径>`、`TZ=Asia/Shanghai` |
| 重启策略 | unless-stopped |

> 群晖用户注意：不要用 Docker GUI 的「添加文件」去挂 `config.json`，要挂**目录**，否则容器无法写入。

---

## 五、访问与反向代理

- 本机：<http://127.0.0.1:8770>
- 局域网：`http://<这台机器 IP>:8770`
- 查看实际映射端口：`docker compose port bmusic 8770`

想挂域名（Nginx）：

```nginx
location / {
    proxy_pass http://127.0.0.1:8770;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    # 试听要拖进度条，必须让 Range 头透传，且不要缓冲
    proxy_set_header Range $http_range;
    proxy_set_header If-Range $http_if_range;
    proxy_buffering off;
    client_max_body_size 0;
}
```

> 没透传 `Range` 的现象：试听能播，但点进度条不动 / 从头开始。
> 本项目本身**不需要 WebSocket**，也不需要 HTTPS（除非你要走公网，那时建议套一层认证）。

---

## 六、日常运维

```bash
cd ~/bmusic

docker compose ps                       # 状态 + 健康
docker inspect --format '{{.State.Health.Status}}' bmusic
docker compose logs -f --tail=100       # 实时日志
docker compose restart                  # 重启
docker compose down                     # 停止并删容器（数据保留）

# 看占了多少空间
docker exec bmusic du -sh /music
df -h "$(grep ^MUSIC_DIR .env | cut -d= -f2)"

# 在容器里用命令行（不经过网页）
docker exec -it bmusic python3 bmusic/cli.py search "晴天 周杰伦"
docker exec -it bmusic python3 bmusic/cli.py get BV1BZbSzZEGT -f flac
```

健康检查是每 30 秒请求一次 `/api/config`，连续 3 次失败标记 `unhealthy`（首次启动给 15 秒宽限）。

---

## 七、升级 / 回滚 / 迁移

### 升级（改了代码或拿到新包）

```bash
docker compose up -d --build
```

> **只 `up -d` 不会重建镜像**，页面还是旧的。必须带 `--build`。

### 回滚

```bash
# 代码层面：用备份文件覆盖回去再重建
cp bmusic/web/index.html.bak-pre-polish bmusic/web/index.html
docker compose up -d --build
```

### 换机器 / 迁移

**不要直接拷镜像**——镜像和 CPU 架构绑定（Apple Silicon 是 `arm64`，Intel NAS 是 `amd64`），
搬过去会报 `exec format error`。正确做法是**搬源码，在目标机重新 build**：

```bash
# 原机器
tar czf bmusic-src.tar.gz --exclude='.git' --exclude='music' --exclude='data' .
# 目标机器
tar xzf bmusic-src.tar.gz -C /opt/bmusic && cd /opt/bmusic
cp .env.example .env && vim .env
docker compose up -d --build
```

同架构要离线搬镜像才用：

```bash
docker save bmusic:1.0.1 | gzip > bmusic-amd64.tar.gz
gunzip -c bmusic-amd64.tar.gz | docker load
```

### 备份

只有两样东西值得备份：

```bash
# 1. 配置（登录态 + 命名规则），几百字节
cp data/config.json ~/bmusic-config-backup.json
# 2. 歌本身（如果你把 MUSIC_DIR 放在 RAID 上，通常已有备份策略）
tar czf music-backup.tar.gz -C "$MUSIC_DIR" .
```

### 卸载

```bash
docker compose down          # 删容器和网络
docker rmi bmusic:1.0.1      # 删镜像
docker builder prune -f      # 清构建缓存
# music/ 和 data/ 是你自己的目录，删不删自己决定
```

> **别用 `docker system prune -a`**——同机器上其他项目的镜像会一起没。

---

## 八、常见问题

| 现象 | 原因 | 处理 |
|---|---|---|
| `pull access denied` / 拉镜像超时 | 国内拉 Docker Hub 不稳 | 本项目基础镜像是 `alpine`，改用国内加速源；或先 `docker pull alpine` 再 build |
| build 卡在 `apk add ffmpeg` 很久 | ffmpeg 依赖 120+ 个包 | 首次可能 5–25 分钟，之后有层缓存秒起；换源 `--build-arg APK_MIRROR=mirrors.aliyun.com` |
| `exec format error` | 镜像架构和机器不符 | 别搬镜像，在目标机 `--build` |
| `port is already allocated` | 8770 被占 | `.env` 里改 `BMUSIC_PORT` |
| 网页打开是空白 / 目录里没歌 | 挂载路径写错或 macOS 没授权该盘 | `docker exec bmusic ls /music` 看容器里是否为空 |
| 下载报 `Permission denied` | 宿主机目录对容器用户不可写 | `chmod 777` 测试，或 `chown` 给运行用户 |
| 媒体库扫不到刚下的歌 | 老文件是 `700` | `docker exec bmusic chmod -R a+rX /music` |
| 网页复制出来的路径打不开 | 没设 `BMUSIC_HOST_PATH` | 设成宿主机对应目录 |
| 只有 192K，没有 Hi-Res | 非大会员 / 未登录 | 网页点「未登录」填 SESSDATA；非会员本来也拿不到 Hi-Res |
| 搜索报 `-412` | B 站风控 | 等几分钟；或填 SESSDATA；或把 `BMUSIC_WORKERS` 降到 1 |
| NAS 上跑着跑着容器被杀 | 内存不足（2G 机型常见） | `BMUSIC_WORKERS=1`，一次下一两首 |
| 试听拖进度条无效 | 反向代理没透传 `Range` | 按第五节配置 `proxy_set_header Range` |
| 转码失败 `Unknown encoder 'libmp3lame'` | 镜像里 ffmpeg 不完整 | 用本仓库 Dockerfile 构建（alpine 版自带 lame/flac/aac） |
| 时间显示不对 | 容器时区 | `.env` 设 `TZ=Asia/Shanghai` |

---

## 九、实机参考（飞牛 fnOS / NAS_IP）

这台是真在跑的配置，可以直接照抄改路径：

```bash
# /opt/bmusic/.env
BMUSIC_PORT=8770
MUSIC_DIR=/mnt/music      # 本地 btrfs 盘，477G 可用 247G
DATA_DIR=/opt/bmusic/data
BMUSIC_WORKERS=3
BILI_SESSDATA=                                 # 留空：非大会员，登录也拿不到 Hi-Res
BMUSIC_HOST_PATH=/mnt/music
TZ=Asia/Shanghai
```

```
状态：docker inspect → healthy，restarts=0
端口：0.0.0.0:8770 → 8770
镜像：bmusic:1.0.1，182 MB
宿主机：fnOS 1.2.1102 / Debian 12 / x86_64 / Celeron N5105 4 核 / 可用内存 0.7 GB
```

> 这台内存只有 2G（可用 0.7G），所以 `BMUSIC_WORKERS=3` 是上限，跑 FLAC 并发时别再加。
> 另外 `trim.music` 媒体库授权路径是旧目录 `/mnt/music`，**不包含现在这个新目录**，
> 媒体库扫不到新下的歌是正常的，需要在媒体库后台改授权路径。

---

## 十、镜像构建参数（进阶）

```dockerfile
ARG ALPINE_VERSION=latest
ARG APK_MIRROR=mirrors.aliyun.com
```

```bash
# 指定 alpine 小版本，避免 latest 漂移
docker build --build-arg ALPINE_VERSION=3.21 -t bmusic:1.0.1 .

# 海外网络换官方源
docker build --build-arg APK_MIRROR=dl-cdn.alpinelinux.org -t bmusic:1.0.1 .
```

为什么不用 `python:3.12-alpine`：国内多数网络拉不动 Docker Hub 的 python 官方镜像，
而 `alpine:latest` 往往已经在本地（或任意加速源都能拿到），`apk add python3` 更稳。
本项目只用标准库，不挑 Python 小版本——实测容器内是 Python 3.14.10 + ffmpeg 8.1.3，转码正常。
