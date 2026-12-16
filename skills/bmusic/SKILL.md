---
name: bmusic
description: 把 B 站视频或分享链接下载成音乐文件（mp3/flac/m4a/wav/aac/opus，自动转码、写 ID3 标签、嵌专辑封面、按歌手归档）。用户发来 bilibili.com 或 b23.tv 链接、BV 号，并要求"下载里面的歌/音乐/BGM/音频"时使用；也支持按歌名搜 B 站再下载，支持多 P 合集批量下载。
---

# bmusic

把 B 站视频的音轨变成音乐文件。用户丢过来一条链接，跑一条命令就下完了。

脚本只依赖 Python 3 标准库，通过 HTTP 调用已部署的 bmusic 服务（本机或局域网/远程都行）。

## 先确认服务在

```bash
{SKILL_DIR}/scripts/bmusic status
```

正常会打印服务地址、下载目录、账号状态。连不上就读下面「服务连不上」。

## 最常用：丢链接直接下

```bash
{SKILL_DIR}/scripts/bmusic get "https://www.bilibili.com/video/BV1BZbSzZEGT?spm_id_from=333.788&vd_source=xxx"
```

这**一条命令就完成全过程**：解析 BV 号 → 取视频信息 → 下载音轨 → ffmpeg 转码 → 联网核对歌名/歌手/专辑 → 写标签 → 嵌封面 → 按歌手建目录 → 输出最终路径。

接受的输入形式（都不用清洗，原样丢进去）：

| 输入 | 例子 |
|---|---|
| 完整网页链接 | `https://www.bilibili.com/video/BV1BZbSzZEGT?spm_id_from=...&vd_source=...` |
| 短链 | `https://b23.tv/AbCdEfG` |
| APP 分享文案 | `【晴天】 https://b23.tv/AbCdEfG 好听` |
| 纯 BV 号 | `BV1BZbSzZEGT` |
| 关键词 | `晴天 周杰伦`（自动搜第一条） |
| 合集指定分 P | 链接带 `?p=3`，或加 `-p 3` |
| 合集批量分 P | `-p all`、`-p 1-10`、`-p 1,2,5-8` |

也支持省略子命令，直接 `bmusic <链接>`，等价于 `get`。

**多 P 合集**：不传 `-p` 时默认下载全部 P；链接里带 `?p=N` 且未传 `-p` 时只下第 N P；传 `-p` 则以 `-p` 为准（如 `-p all`、`-p 3`、`-p 1-10`、`-p 1,2,5-8`）。

## 常用操作

```bash
# 下成无损（源有无损才有效，否则会自动降级）
{SKILL_DIR}/scripts/bmusic get <链接> -f flac

# 其他格式
{SKILL_DIR}/scripts/bmusic get <链接> -f m4a     # 苹果生态
{SKILL_DIR}/scripts/bmusic get <链接> -f wav

# 合集里只要第 3P
{SKILL_DIR}/scripts/bmusic get <链接> -p 3

# 多 P 合集批量下载
{SKILL_DIR}/scripts/bmusic get <链接> -p all            # 全部 P
{SKILL_DIR}/scripts/bmusic get <链接> -p 1-10           # 连续范围
{SKILL_DIR}/scripts/bmusic get <链接> -p 1,2,5-8        # 多选 / 多段
{SKILL_DIR}/scripts/bmusic get <链接> -p all --no-wait  # 只提交不等，之后用 tasks 看进度

# 先搜再挑
{SKILL_DIR}/scripts/bmusic search "稻香 周杰伦" -n 5
{SKILL_DIR}/scripts/bmusic get BV1xxxxx

# 查看任务队列
{SKILL_DIR}/scripts/bmusic tasks
```

批量下载会返回汇总：完成数、失败数、进行中数量；失败项会列出标题与错误，超时未完成时提示用 `tasks` 继续查看。

## 输出怎么读

```
歌曲    【𝐇𝐢-𝐑𝐞𝐬无损音质】｜《晴天》- 周杰伦 -'故事的小黄花'
UP      VV音乐局
视频    BV1BZbSzZEGT
格式    mp3

落盘    /music/周杰伦/周杰伦 - 晴天_HQ.mp3
大小    10.3MB
音质    192K
状态    已存在
```

- **落盘** 是最终文件路径，直接报给用户
- **大小** 是转码后的文件大小
- **音质** 是 B 站源的实际音轨，`192K` / `132K` / `64K` / `Hi-Res` / `杜比`
- **状态** 可能是 `完成` 或 `已存在`（同视频同歌名已在库里，没有重复下载）
- 多 P 批量下载时最后一个「落盘」显示的是文件所在目录（不是单个文件）

文件名规则：`歌手/歌手 - 歌名_标记.格式`

- 标记 `_SQ` = 无损源，`_HQ` = 有损源，`off` 模式不加
- 歌名、歌手、专辑优先用联网查到的正版信息，查不到才从视频标题猜

文件名里的歌手是**联网核对过的真歌手**，不是 UP 主名。所以可能和视频标题里的名字不一样——这是对的。

## 服务连不上

```bash
# 看服务是否在跑
docker ps | grep bmusic

# 指定服务地址（脚本默认探测 http://127.0.0.1:8770）
export BMUSIC_URL=http://<主机IP>:8770
{SKILL_DIR}/scripts/bmusic status
```

部署请参考仓库根目录的 `README.md` / `DOCKER.md`。

## 路径换算

服务在容器里跑时，输出路径是容器视角的 `/music/...`。要翻成宿主机真实路径，设环境变量：

```bash
export BMUSIC_HOST_PATH=/你的音乐下载目录
```

不设就直接显示 `/music/...`，报给用户时补一句「对应宿主机上的 `<宿主目录>`」即可。

## 失败时怎么办

| 现象 | 原因 | 处理 |
|---|---|---|
| `连不上 bmusic 服务` | 服务停了 / 地址变了 | `export BMUSIC_URL=...` 或去起服务 |
| `没从输入里找到 BV 号` | 链接不完整或被截断 | 让用户重发完整链接 |
| `搜不到「xxx」` | 关键词太偏 | 换个关键词，或用视频链接 |
| `分 P x 超出范围` | `-p` 超合集总 P 数 | 按提示改范围 |
| 下载完成但歌名奇怪 | 视频标题没有可比对的歌名 | 让用户在网页上点 ✏️ 手动改，或改用 `-p`/关键词重下 |
| `音质 64K` | 这个视频源本身只有 64K | 说明源上限如此，换个投稿或让用户传无损源 |
| 失败 `-412` | B 站风控 | 稍等几分钟重试；登录 SESSDATA 能缓解 |

## 音质上限说明

下载音质**取决于 UP 主上传的源**，不是工具能决定的：

- B 站普通投稿音轨一般只有 `192K`（mp4a.40.2）
- 标着「Hi-Res / 无损」的视频，如果 UP 主真传了 FLAC，能拿到 `30251` 无损轨
- 大会员账号能拿到更高码率，普通账号拿不到

所以不要说"能下无损"，要说"能下 B 站有的最高音轨"。

## 换歌名 / 改作者

网页界面（`http://<主机>:8770/`）上每首下完的歌右侧有 ✏️ 按钮：

- 弹窗里能改歌手、歌名、专辑、封面
- 点「🔍 联网识别」让服务去 QQ 音乐 / 网易云 / iTunes 查候选，点一条就自动填好
- 保存后文件会按新名字重命名并移动到对应歌手目录，标签和封面一起改

任务栏上的「🔍 全部识别」会把整个库扫一遍批量改名。
