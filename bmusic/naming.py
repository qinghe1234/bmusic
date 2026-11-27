#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""文件命名与音质标记规则。

对齐「黄霄雲 - 星辰大海_SQ.flac」这种库内习惯：

    {艺术家} - {歌名}{音质标记}.{扩展名}

音质标记：
    _SQ  lossless（源是真无损：FLAC 流 / 码率 ≥ 800k）
    _HQ  有损高码率（192K AAC 转出来的都算这里）
    空   关闭标记

可用模板变量：
    {artist} {title} {album} {up} {bvid} {part} {tag} {quality} {ext}
"""

from __future__ import annotations

import re

_BAD = re.compile(r'[\\/:*?"<>|\r\n\t]+')

# 默认命名模板：与 /12tb/music/无损/{歌手}/{歌手} - {歌名}_SQ.flac 一致
DEFAULT_TEMPLATE = "{artist} - {title}{tag}"

# 源码率多少以上算真无损
LOSSLESS_BANDWIDTH = 800_000

TAG_LOSSLESS = "_SQ"
TAG_LOSSY = "_HQ"


def safe_filename(name: str, maxlen: int = 160) -> str:
    name = _BAD.sub("_", (name or "").strip())
    name = re.sub(r"\s+", " ", name).strip(" .")
    return (name or "untitled")[:maxlen]


def is_lossless_source(stream: dict | None) -> bool:
    """判断原始音轨是不是真无损。"""
    if not stream:
        return False
    if stream.get("flac"):
        return True
    return int(stream.get("bandwidth") or 0) >= LOSSLESS_BANDWIDTH


def quality_tag(fmt: str, lossless: bool = False, enabled: bool = True) -> str:
    if not enabled:
        return ""
    if fmt in ("wav",) and lossless:
        return TAG_LOSSLESS
    return TAG_LOSSLESS if lossless else TAG_LOSSY


def render(template: str, *, artist: str = "", title: str = "",
           album: str = "", up: str = "", bvid: str = "",
           part: int | None = None, tag: str = "",
           quality: str = "", ext: str = "") -> str:
    """按模板拼文件名（不含扩展名）。未知变量保持原样不动。"""
    fields = {
        "artist": artist or "未知艺术家",
        "title": title or "未命名",
        "album": album or "",
        "up": up or "",
        "bvid": bvid or "",
        "part": f"P{part}" if part else "",
        "tag": tag,
        "quality": quality or "",
        "ext": ext,
    }
    out = template
    for k, v in fields.items():
        out = out.replace("{" + k + "}", str(v))
    out = re.sub(r"\s{2,}", " ", out)
    return safe_filename(out.strip(" -_."))


def build_filename(*, template: str = DEFAULT_TEMPLATE, artist: str = "",
                   title: str = "", album: str = "", up: str = "",
                   bvid: str = "", part: int | None = None,
                   fmt: str = "mp3", lossless: bool = False,
                   tag_on: bool = True) -> str:
    """算出最终文件名，含扩展名。"""
    tag = quality_tag(fmt, lossless, tag_on)
    stem = render(
        template or DEFAULT_TEMPLATE,
        artist=artist, title=title, album=album, up=up,
        bvid=bvid, part=part, tag=tag, quality=tag.lstrip("_"), ext=fmt,
    )
    # 模板里没写 {ext} 时自动补
    if not stem.lower().endswith("." + fmt):
        stem = f"{stem}.{fmt}"
    return stem


def build_relpath(*, subdir: str = "artist", artist: str = "", **kw) -> str:
    """返回相对路径：subdir='artist' 时放到 {artist}/ 子目录。"""
    name = build_filename(artist=artist, **kw)
    if subdir == "artist" and artist:
        return f"{safe_filename(artist, 60)}/{name}"
    return name


# --------------------------------------------------------- 从脏标题里猜歌名/歌手
_BRACKET = re.compile(r"《([^《》]{1,80})》")
_NOISE = re.compile(
    r"[【\[（(][^】\]）)]{0,30}(无损|Hi-?Res|4K|8K|MV|官方|高清|完整版|音质|纯享|"
    r"收藏|搬运|字幕|动态歌词|歌词|现场|Live版)[^】\]）)]{0,10}[】\]）)]", re.I)
_DASH_SP = re.compile(r"\s+[-–—|｜]+\s+")     # 带空格，可信分割
_DASH_ANY = re.compile(r"\s*[-–—|｜]+\s*")
# 明显是文案而不是名字的字符
_PROSE = re.compile(r"[…，。！？、；：\"“”‘’]|\d{2}:\d{2}|\d+万|播放|订阅|合集|更新")


def clean_title(raw: str) -> str:
    """去掉【Hi-Res 无损】这类装饰标记。"""
    t = _NOISE.sub(" ", raw or "")
    t = re.sub(r"\s{2,}", " ", t).strip(" -_|｜.\t")
    return t.strip()


def _looks_like_name(p: str) -> bool:
    p = (p or "").strip()
    return bool(p) and 1 <= len(p) <= 14 and not _PROSE.search(p)


def guess_title(raw: str) -> str:
    """歌名候选：《歌名》 > 「 A - B 」的 B > 去噪整串。"""
    t = raw or ""
    m = _BRACKET.search(t)
    if m:
        return clean_title(m.group(1))

    cleaned = clean_title(t)
    parts = [x.strip() for x in _DASH_SP.split(cleaned) if x.strip()]
    if len(parts) >= 2:
        return clean_title(parts[-1])

    # 无空格破折号时整串当歌名，不瞎拆
    return cleaned


def guess_artist(raw: str) -> str:
    """歌手候选：《歌名》后面的第一段 > 《歌名》前面的短名字 > 空。"""
    t = raw or ""
    m = _BRACKET.search(t)
    if m:
        tail = [x.strip() for x in _DASH_ANY.split(t[m.end():]) if x.strip()]
        for p in tail:
            p = clean_title(p)
            if _looks_like_name(p):
                return p
        head = [x.strip() for x in _DASH_ANY.split(t[:m.start()]) if x.strip()]
        for p in reversed(head):
            p = clean_title(p)
            if _looks_like_name(p):
                return p
        return ""

    cleaned = clean_title(t)
    parts = [x.strip() for x in _DASH_SP.split(cleaned) if x.strip()]
    if len(parts) >= 2 and _looks_like_name(parts[0]):
        return clean_title(parts[0])
    return ""


# ------------------------------------------------------------ tag_mode 解析
TAG_MODES = ("auto", "sq", "hq", "off")


def tag_enabled(tag_mode: str = "auto") -> bool:
    return (tag_mode or "auto") != "off"


def resolve_lossless(tag_mode: str = "auto", real_lossless: bool = False) -> bool:
    """tag_mode: auto=按源, sq=一律无损标记, hq=一律有损标记, off=不加。"""
    mode = (tag_mode or "auto").lower()
    if mode == "sq":
        return True
    if mode == "hq":
        return False
    return bool(real_lossless)
