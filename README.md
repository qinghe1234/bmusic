# bmusic · B 站音乐搜索 & 下载

搜索 B 站视频 → 抽离音轨 → 转成 mp3 / flac / m4a / wav，自动写 ID3 标签 + 嵌入封面。

纯 Python 标准库实现，**零第三方依赖**，只需要系统里有 `ffmpeg`。

<p align="center">
  <img src="docs/screens/ui-1440.jpg" alt="bmusic 界面" width="880">
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/python-3.10%2B-blue.svg" alt="Python 3.10+">
  <img src="https://img.shields.io/badge/%E4%BE%9D%E8%B5%96-0-brightgreen.svg" alt="零依赖">
  <img src="https://img.shields.io/badge/docker-%E6%94%AF%E6%8C%81-2496ED.svg" alt="Docker">
</p>

### 能干什么

- **搜歌** —— 输入歌名 / 关键词，直接出 B 站视频卡片，点一下就开始下
- **粘链接** —— B 站视频链接、APP 分享文案、`BV` 号都能认，合集自动弹分 P 选择
- **试听** —— 卡片左上角 ▶ 直接听，不用先下载（透传 Range，能拖进度条）
- **自动核对信息** —— 从 QQ 音乐 / 网易云 / iTunes 反查真正的歌名、歌手、专辑、封面，按 UP 主 + 合集名 + 时长打分筛选
- **转码 + 写标签** —— mp3 / flac / m4a / wav / aac / opus，ID3 标签齐全，封面嵌进文件
- **按歌手归档** —— `歌手/歌手 - 歌名_HQ.mp3`，重名不覆盖，音质更好才替换
- **纯标准库** —— 零第三方依赖，只要有 `ffmpeg`

```
bmusic/
├── bmusic/
│   ├── bili.py        B 站 API 客户端（WBI 签名、搜索、取音轨、流式下载）
│   ├── convert.py     ffmpeg 封装（转码 / 写标签 / 嵌封面）
│   ├── downloader.py  单曲下载编排（选清晰度 → 下载 → 转码 → 命名）
│   ├── metadata.py    跨平台歌曲元信息核对（QQ 音乐 / 网易云 / iTunes）
│   ├── naming.py      文件名与目录规则
│   ├── cli.py         命令行入口
│   ├── server.py      本地网页服务
│   └── web/index.html 网页界面（单文件，无构建）
├── skills/bmusic/     Agent Skill 客户端（HTTP 薄封装，支持多 P 批量下载）
├── Dockerfile  docker-compose.yml  .env.example
├── start.sh  stop.sh
├── DOCKER.md          Docker 部署手册（挂载 / 权限 / 反代 / 迁移）
├── docs/screens/      界面截图
└── README.md  LICENSE
```

---

## 用 Docker 跑

装好 Docker 之后两条命令：

```bash
docker compose up -d --build  # 构建 + 启动
open http://127.0.0.1:8770/
```

**挂载目录、权限属主、端口、反向代理、升级迁移、常见报错**这些，单独写在
**[DOCKER.md](DOCKER.md)** 里（只在仓库根目录，不进镜像）。最常用的两条：

```bash
MUSIC_DIR=/Volumes/12tb/music/无损    # 歌存哪
BMUSIC_HOST_PATH=/Volumes/12tb/music/无损   # 「复制路径」给宿主机真实路径
```

不想用 compose 就手动来：

```bash
docker build -t bmusic:1.0.0 .
docker run -d --name bmusic \
  -p 8770:8770 \
  -v "$PWD/music:/music" \
  -v "$PWD/data:/data" \
  bmusic:1.0.0
```

两个卷各管一摊：

| 卷 | 作用 |
|---|---|
| `./music:/music` | 下好的歌落这儿，按歌手分子目录 |
| `./data:/data` | 登录态（SESSDATA）和命名设置，删容器不丢 |

登录两种方式，**二选一**：

- 打开网页点右上角「未登录」按钮，粘贴 SESSDATA（会存进 `/data/config.json`，重启还有效）
- 或者启动时给环境变量 `-e BILI_SESSDATA=xxxx%2C...`

> 环境变量优先级高于配置文件。设了 `BILI_SESSDATA` 之后，网页里再登录也不会生效，
> 想用网页登录就别传这个环境变量。

容器里也能直接跑 CLI：

```bash
docker exec -it bmusic python3 bmusic/cli.py search "晴天 周杰伦"
docker exec -it bmusic python3 bmusic/cli.py get BV1BZbSzZEGT -f flac
```

容器里没有桌面环境，所以任务行不提供「在文件夹中显示」，改成了 **📋 复制路径**：
复制出来的是**宿主机上的真实路径**（容器内 `/music/...` 会按 `BMUSIC_HOST_PATH` 换算），
贴到 Finder「前往 → 前往文件夹」或资源管理器地址栏就能直接跳过去。

## 快速开始

### 0. 一条命令起服务

```bash
cd ~/bmusic
./bmusic/start.sh            # 启动（已在跑就直接提示地址）
./bmusic/start.sh status     # 看状态
./bmusic/start.sh stop       # 停止
./bmusic/start.sh log        # 看日志
```

然后浏览器打开 **http://127.0.0.1:8770/**

### 1. 网页界面（推荐）

```bash
cd ~/bmusic
python3 bmusic/cli.py ui
```

浏览器打开 <http://127.0.0.1:8770>。

界面分三层：顶部是搜索栏，中间是结果卡片，**底部悬浮着一块下载面板**（可收起成右下角小胶囊）。

### 两种用法

**A. 复制链接直接下（最省事）**

把 B 站视频链接粘进搜索框就行，**不用点任何按钮，粘贴即开始下载**：

```
https://www.bilibili.com/video/BV1zXd8B9EEd?spm_id_from=333.788.player.switch&vd_source=...
```

- 整条链接带着 `?spm_id_from=...&vd_source=...&trackid=...` 一堆参数也没关系，自动提 BV 号
- 只贴 `BV1zXd8B9EEd` 也行
- 链接带 `&p=3` 会**自动只下第 3P**
- 手机 App 分享出来的 `https://b23.tv/xxxx` 短链也支持（自动跟随跳转）
- App 分享的整段文案（「【标题】 https://b23.tv/xxx 好听」）也认
- 也可以在搜索框里 `Ctrl+V` 或点「📋 粘贴链接」按钮

**B. 搜歌名，挑着下**

1. 输入歌名 / 歌手，回车
2. 卡片左上角 ▶ **可以先试听**（不下载，直接串流播放，进度条可拖）
3. 点卡片本体勾选（多 P 合集会弹出选集面板，可全选）
4. 悬浮面板里选格式 → 「下载所选」
5. 下完点行尾 **📋** 复制文件完整路径（宿主机路径），或点 **✏️** 就地改歌名/歌手/专辑/封面

默认保存到 `~/Music/bilibili`，页面上「打开目录」可直接跳过去。

### 界面上的几个小设计

| 位置 | 行为 |
|---|---|
| 底部面板 | 一直悬浮在信息流上方，可点「—」收成右下角胶囊，**状态记在 localStorage**，刷新后保持 |
| 卡片 ▶ | 试听（不落盘）；再点暂停；点另一首自动换歌 |
| 播放条 | 出现在面板正上方，显示歌名 / UP 主 / 音质 / 进度，可拖进度条 |
| 任务行 ✏️ | 就地展开编辑区，可以直接填歌手/歌名/专辑、联网猜、换封面，不用弹窗 |
| 任务行 📋 | 复制文件在宿主机上的完整路径；非 https 页面自动回退到 textarea 复制 |
| 已存在 | 同一首歌重复下载时显示灰条 + `已存在 · 10.3 MB`，不会生成 `晴天 (2).mp3` |

### 2. 命令行：搜索 + 直接下第一个结果

```bash
python3 bmusic/cli.py get "晴天 周杰伦" -y
```

### 3. 命令行：按 BV 号 / 链接下载

```bash
python3 bmusic/cli.py dl BV1BZbSzZEGT

# 整条链接，参数再长也能自动提 BV 号
python3 bmusic/cli.py dl "https://www.bilibili.com/video/BV1zXd8B9EEd?spm_id_from=333.788.player.switch&vd_source=79cc99&trackid=web_related_0.router-related-2589621-k2x2j.1795788435954.117"

python3 bmusic/cli.py dl "https://www.bilibili.com/video/BV1fx411N7bU?p=3"
python3 bmusic/cli.py dl BV1fx411N7bU -P 3          # 合集只下第 3P
python3 bmusic/cli.py dl BV1BZbSzZEGT -f flac
```

### 4. 只搜索看看

```bash
python3 bmusic/cli.py search "周杰伦" --order click -n 20
```

### 5. Agent Skill 客户端：多 P 批量下载

`skills/bmusic/` 是一个通过 HTTP 调用 bmusic 服务的轻量客户端（只依赖 Python 标准库），可作为 DSH/Agent Skill 安装（把 `skills/bmusic/` 放进 `~/.dsh/skills/bmusic/`）。

```bash
export BMUSIC_URL=http://<主机>:8770
skills/bmusic/scripts/bmusic get BV1q4FTeBEMj -p all       # 合集全部 P
skills/bmusic/scripts/bmusic get BV1q4FTeBEMj -p 1-10      # 范围
skills/bmusic/scripts/bmusic get BV1q4FTeBEMj -p 1,2,5-8   # 多选 / 多段
skills/bmusic/scripts/bmusic get BV1q4FTeBEMj -f flac      # 不填 -p 时多 P 合集默认全下
skills/bmusic/scripts/bmusic get BV1q4FTeBEMj -p all --no-wait
```

批量下载会等到所有任务结束（或超时）并输出完成/失败汇总；`--no-wait` 只提交任务，之后用 `skills/bmusic/scripts/bmusic tasks` 查看队列。

---

## 常用参数

| 参数 | 说明 |
|---|---|
| `-o, --output` | 保存目录，默认当前目录（网页版默认 `~/Music/bilibili`） |
| `-f, --format` | `mp3` `m4a` `flac` `wav` `aac` `opus`，默认 `mp3` |
| `--bitrate` | 有损编码码率，默认 `320k` |
| `--no-cover` | 不嵌入封面 |
| `-P, --part` | 只下指定分 P（合集 / 多 P 视频） |
| `--order` | 搜索排序：`click` 播放量 / `pubdate` 最新 / `stow` 收藏 |
| `-n, --number` | `get` 下前 N 个结果 |
| `-y, --yes` | 跳过确认 |
| `--artist` | 手动指定歌手（覆盖自动识别） |
| `--title` | 手动指定歌名 |
| `--album` | 手动指定专辑 |

### 环境变量

| 变量 | 作用 |
|---|---|
| `BILI_SESSDATA` | B 站登录 cookie，登录后能拿到更高码率 / 会员音质 / Hi-Res |
| `BMUSIC_HOST` / `BMUSIC_PORT` | 网页服务监听地址，默认 `127.0.0.1:8770` |
| `BMUSIC_OUT` | 网页版默认保存目录 |
| `BMUSIC_WORKERS` | 网页版并发下载线程数，默认 3 |
| `FFMPEG` | 手动指定 ffmpeg 路径 |

### 登录（推荐，一次配好长期有效）

**方式一：网页上点一下**（最省事）

打开 <http://127.0.0.1:8770> → 右上角点「🔑 未登录」→ 粘贴 SESSDATA → 确定。
成功后按钮会变成绿色「🔓 你的昵称」，之后所有下载都自动带登录态。
SESSDATA 会存进 `bmusic/config.json`（权限 600），重启服务不用再填。

**方式二：命令行一次性**

```bash
export BILI_SESSDATA="xxxxx%2Cxxxxx%2Cxxxxx*xx"
python3 bmusic/cli.py ui
```

**SESSDATA 从哪拿**

浏览器登录 B 站 → F12 → Application（应用）→ Cookies → `https://www.bilibili.com`
→ 找到 `SESSDATA` → 复制 Value 那整串（很长，包含 `%2C` 这种转义，**原样全复制**）。

**登录能带来什么**

| | 未登录 | 登录 |
|---|---|---|
| 搜索被 -412 风控 | 偶尔 | 基本不会 |
| 普通视频 192K 音轨 | ✅ | ✅ |
| 大会员视频 / 番剧 / 付费课程 | ❌ | 有会员则可下 |
| Hi-Res 无损 / 杜比音轨 | ❌ | 需要大会员 |

配置文件长这样，也可以手动改：

```json
{ "sessdata": "你从浏览器复制的那串，通常长这样：xxxxxxxx%2C1799..." }
```

优先级：`--sessdata` 参数 > 环境变量 `BILI_SESSDATA` > `bmusic/config.json`。

---

## 下载时就会自动核对歌曲信息

不用等下完再手点识别：**音轨还在下载的时候，程序就并行去 QQ 音乐 / iTunes / 网易云查这首歌**，
下完立刻用查到的真实歌名、歌手、专辑和正版专辑封面落盘。分数不够就退回原标题，不会硬套。

匹配靠三件事投票：

| 信号 | 权重 | 说明 |
|---|---|---|
| 时长吻合 | ≤2s +90 / ≤5s +55 / ≤12s +20 | 最强信号，视频总时长和歌曲时长能对上基本就定了 |
| 歌名一致 | 完全相等 +130 / 包含 +55 | 比对前会剥掉「【1st JAY】」这类版本水印 |
| 歌手出现在 UP 主名 / 合集标题里 | +50 / +40 | UP 主就是歌手本人 → 原唱；合集叫「周杰伦全MV」→ 分 P 也能认出来 |

合集分 P 只拿**该 P 自己的时长**去比（几百 P 加起来的总时长拿来匹配等于瞎蒙），
单 P 视频也不会用它的分 P 名（那常是 UP 主随手写的「3.27 太阳」）。

## 命名规则 · 封面 · 改作者

### 文件名长什么样

默认按「艺术家 - 歌名 + 音质标记」命名，并且按艺术家分目录，方便直接扔进音乐库：

```
黄霄雲/黄霄雲 - 星辰大海_SQ.flac
张信哲、黄霄雲/张信哲、黄霄雲 - 画心 (Live)_SQ.flac
周杰伦/周杰伦 - 晴天_HQ.mp3
```

| 规则 | 说明 |
|---|---|
| `{artist} - {title}{tag}` | 默认模板，可在 `bmusic/config.json` 的 `template` 里改 |
| `subdir: "artist"` | 按艺术家建子目录；设成 `""` 就全部平铺在一个目录 |
| `_SQ` / `_HQ` | `_SQ` = 源本身是 FLAC/无损，`_HQ` = 源是有损 AAC 转出来的 |
| `tag_mode` | `auto` 按源自动判断 / `sq` 一律加 `_SQ` / `hq` 一律 `_HQ` / `off` 不加标记 |
| 多人 | 用「、」连接，跟 QQ 音乐和用户音乐库的习惯一致 |

### 封面

- 下载时自动把封面**嵌进文件**（ID3 的 APIC / FLAC 的 PICTURE），播放器直接显示
- 勾选 `cover.jpg` 还会在歌曲同目录额外存一份 `cover.jpg`，给某些只认外部封面的播放器用
- 联网识别时封面会换成 QQ 音乐 500×500 的正版专辑封面（原来是 B 站视频截图）

### 两种改名方式

**单个改**：任务完成后点行尾的 ✏️，弹窗里可以直接改歌手 / 歌名 / 专辑 / 封面，保存后文件会按新规则改名、目录也跟着换。

**联网识别**（推荐）：弹窗里点 `🔍 联网识别`，会同时查 **QQ 音乐 / iTunes / 网易云**，拿歌名 + 歌手 + 时长三个维度打分，把最像的那条列出来。点一条就自动填好，点保存即改名。

打分很依赖**时长**：B 站视频的音轨时长和正版歌曲时长通常差不到 1 秒，靠这个能精准挑出正确版本，而不是撞名撞到翻唱。

**批量识别**：任务栏的 `🔍 全部识别` 会对所有已完成的歌跑一遍联网查询，分数够高的直接改名，太低的跳过（避免张冠李戴）。

---

## 音质说明

音轨从 DASH 流里挑，按码率从高到低：

| 清晰度 id | 含义 |
|---|---|
| 30251 | Hi-Res 无损（FLAC） |
| 30250 | 杜比全景声 |
| 30280 | 192K |
| 30232 | 132K |
| 30216 | 64K |

另外若有 `dash.flac.audio` 会优先用真 FLAC 源。

注意：**音轨质量取决于 UP 主上传的源**。很多视频本身就是 132K AAC，转成 320k mp3 只是封装变化，不会凭空变清晰；要真无损得原视频带了 Hi-Res 且账号有权限。

`-f flac` 是从 AAC 源无损转封装成 FLAC 容器（不二次损失，但也不是真无损），只有源本身是 FLAC 时才是真无损。

---

## 界面设计与实现细节

配色 token、组件结构、交互清单、响应式断点、对比度实测值和调试/回滚方法，都写在 **[UI.md](bmusic/UI.md)** 里。

---

## 网页版 API

界面上所有操作都能直接调接口，方便写脚本：

```
GET  /api/search?q=关键词&page=1&order=click     搜索
GET  /api/resolve?url=<链接或BV号>                链接/BV 号 → 视频信息（含分 P）
POST /api/login                                  更新 SESSDATA（空串=退出）
GET  /api/pages?bvid=BV1xx                       取分 P 列表
GET  /api/lookup?id=<任务id>                      联网查真实歌曲信息（QQ/iTunes/网易云）
GET  /api/guess?title=<脏标题>                     纯本地解析歌名歌手
GET  /api/cover?id=<任务id>                       取已嵌入的封面图
GET  /api/img?url=<图片地址>&w=320               图片代理（绕开图床防盗链，w 为缩略宽）
GET  /api/preview?bvid=BV1xx&part=1              取试听流地址（最高音轨）
GET  /api/stream?bvid=BV1xx&cid=..&q=30280       音轨流转发（支持 Range，可拖进度条）
POST /api/retag      {"id":"..","artist":"..","title":"..","album":"..","cover_url":".."}
                                                  改标签 + 按规则改名 + 换封面
POST /api/autorename {"apply":true}               批量联网识别并改名
GET  /api/tasks                                  任务队列状态（每项带 host_path 宿主路径）
GET  /api/config                                 配置信息
POST /api/download   {"items":[{"bvid":"..","part":1}],"format":"mp3"}
POST /api/reveal     {"id":"任务id"}             定位文件（无桌面环境下返回提示）
POST /api/open-dir                               打开保存目录
POST /api/clear                                  清空已完成任务
```

---

## 实现要点

**WBI 签名**：B 站 2023 年后给 web 接口加了 `w_rid` 签名。流程是从 `/x/web-interface/nav` 拿 `wbi_img.img_url` 和 `sub_url`，取文件名拼成 raw 串，按 64 位重排表 `MIXIN_KEY_ENC_TAB` 打乱取前 32 位得 mixin key；参数剔除 `[!'()*]`、按 key 排序 urlencode、加 `wts` 时间戳，最后 `md5(query + mixin_key)` 就是 `w_rid`。

**防 -412**：先请求 `/x/frontend/finger/spi` 拿 `b_3` / `b_4`，写进 cookie 的 `buvid3` / `buvid4`。不带这个搜索接口大概率返回 -412 风控。

**防盗链**：下载音轨的 CDN 要求 `Referer: https://www.bilibili.com/` + 桌面 UA，否则 403。

**分 P**：`/x/web-interface/view` 返回的 `pages` 数组每项有独立 `cid`，playurl 必须用对应 P 的 cid 才能拿到该 P 的音轨。

**免转码路径**：如果目标格式是 m4a、不要封面、且源就是 `audio/mp4`，直接 `ffmpeg -c copy` remux，不重编码，秒完成且零损失。

---

## 常见问题

**搜索报 -412 / 空结果**
B 站风控，换网络或加 `BILI_SESSDATA`。频繁搜索也会触发，等一下再试。

**下载 403**
CDN 防盗链，检查请求头是否带 Referer。代码里已经处理，若自己改代码注意别丢。

**转码很慢**
默认 320k mp3 是重编码。要快就用 `-f m4a`（走 remux）或 `-f flac`（编码快）。

**文件名太长**
`build_name` 会截到 120 字符，超长会自动加序号防覆盖。

**ffmpeg not found**
```bash
brew install ffmpeg
# 或指定路径
export FFMPEG=/opt/homebrew/bin/ffmpeg
```

---

## 原理链路

```
关键词
  └─ WBI 签名 → /x/web-interface/wbi/search/type → 视频列表（bvid / 标题 / UP / 时长 / 封面）
       └─ /x/web-interface/view → cid + pages（分 P）
            └─ /x/player/wbi/playurl (fnval=4048) → dash.audio[] 各码率音轨 URL
                 └─ urllib 流式下载 .m4s → 临时目录
                      └─ ffmpeg 转码 + ID3 标签 + attached_pic 封面
                           └─ "UP主 - 标题.mp3"
```
---

## 贡献

```bash
git clone https://github.com/qinghe1234/bmusic.git
cd bmusic
python3 bmusic/cli.py ui          # 本地起服务，改 web/index.html 刷新即生效
```

改完提交 PR 就行。几个原则：不引入第三方依赖、不破坏 `--help` 的命令行兼容性、
界面改动请附截图。已知待办：歌手名简繁体统一（库里「黄霄云」与接口返回「黄霄雲」会分裂成两个目录）。

## 许可

[MIT](LICENSE)

## 说明

仅供个人学习与自用备份。下载内容请自行确认使用范围，尊重版权方与 UP 主。
