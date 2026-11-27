#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""编排层：搜索 -> 选曲 -> 取音轨 -> 下载 -> 转码 -> 落盘。"""

from __future__ import annotations

import os
import re
import tempfile
import time

from .bili import BiliClient, BiliError, _dur_sec as _to_sec, parse_bvid
from .convert import (SUPPORTED_FORMATS, extract_cover, has_cover,
                      probe_bitrate, read_meta, remux_copy, retag,
                      transcode, write_cover_file)
from .naming import (DEFAULT_TEMPLATE, build_relpath, guess_artist, guess_title,
                     is_lossless_source, quality_tag, resolve_lossless,
                     safe_filename, tag_enabled)

_BAD = re.compile(r'[\\/:*?"<>|\r\n\t]+')


def _fix_modes(path, dest_dir, cover_file=None):
    """把成品改成 644、目录 755。

    有些文件系统（例如某些 NAS 的用户目录）在创建时会强制 0700，
    导致同机器上的其他用户（媒体库服务、SMB 访问）读不到。显式 chmod 能覆盖掉。
    失败不影响下载结果，静默跳过。
    """
    targets = [path]
    if cover_file:
        targets.append(cover_file)
    for f in targets:
        try:
            os.chmod(f, 0o644)
        except OSError:
            pass
    for d in (dest_dir,):
        try:
            os.chmod(d, 0o755)
        except OSError:
            pass


def safe_filename(name: str, maxlen: int = 120) -> str:
    name = _BAD.sub("_", (name or "").strip())
    name = re.sub(r"\s+", " ", name).strip(" ._")
    return (name or "untitled")[:maxlen]


def build_name(title: str, author: str, fmt: str, *,
               template: str = DEFAULT_TEMPLATE, lossless: bool = False,
               tag_on: bool = True) -> str:
    """`歌手 - 标题_SQ.ext`，与本地音乐库命名一致。"""
    return build_relpath(
        subdir="none", template=template, artist=author, title=title,
        fmt=fmt, lossless=named_lossless, tag_on=show_tag,
    )


def unique_path(out_dir: str, filename: str) -> str:
    path = os.path.join(out_dir, filename)
    if not os.path.exists(path):
        return path
    stem, ext = os.path.splitext(filename)
    for i in range(2, 1000):
        p = os.path.join(out_dir, f"{stem} ({i}){ext}")
        if not os.path.exists(p):
            return p
    return os.path.join(out_dir, f"{stem}-{int(time.time())}{ext}")


def download_song(client: BiliClient, bvid: str, out_dir: str = ".",
                  fmt: str = "mp3", bitrate: str = "320k",
                  cover: bool = True, progress=None,
                  cancel=None, prefer_lossless: bool = True,
                  cid: int | None = None, part: int | None = None,
                  artist: str | None = None, title: str | None = None,
                  album: str | None = None,
                  cover_url: str | None = None, save_cover: bool = False,
                  template: str | None = None, tag_on: bool | None = None,
                  subdir: str = "artist", tag_mode: str | None = None,
                  auto_guess: bool = True, meta_lookup: bool = True,
                  meta_timeout: float = 25.0) -> dict:
    """下载单个视频的音轨并转码。

    progress(dict) 回调字段：
      stage: 'info' | 'download' | 'convert' | 'done'
      percent: 0-100 (download 阶段)
      got/total: 字节
    """
    fmt = fmt.lower()
    if fmt not in SUPPORTED_FORMATS:
        raise ValueError(f"格式应为 {SUPPORTED_FORMATS}")

    if progress:
        progress({"stage": "info", "percent": 0})

    info = client.video(bvid)
    pages = info.get("pages") or []

    # 分 P：给了 part 就按 P 号取 cid 和分 P 标题
    part_title = ""
    part_dur = 0
    if part:
        pg = next((p for p in pages if p.get("page") == part), None)
        if pg:
            cid = pg.get("cid")
            part_title = (pg.get("part") or "").strip()
            part_dur = _to_sec(pg.get("duration"))    # 分 P 时长是 "3:58" 这种格式

    cid = cid or info["cid"]

    # 多 P 视频且指定了分 P 时，标题带上 P 号免得文件互相覆盖语义不清
    vid_title = info["title"]
    if part and len(pages) > 1 and part_title:
        vid_title = f"{vid_title} - P{part} {part_title}"

    # 联网查真实曲目信息（QQ 音乐 / iTunes / 网易云）。这一步跟音轨下载并行，
    # 下载本身要几秒，查一次几乎不增加总耗时，但能拿到正版专辑名和封面。
    finder = None
    if meta_lookup and not (title and artist and album):
        try:
            from concurrent.futures import ThreadPoolExecutor
            from .metadata import lookup as _meta_lookup
            _pool = ThreadPoolExecutor(max_workers=1)
            # 合集的总时长是几百 P 加起来的，拿它去匹配等于瞎蒙；
            # 指定了分 P 就用该 P 自己的时长和标题
            _dur = part_dur or _to_sec(info.get("duration"))
            # 单 P 视频也有 part 名，但那是 UP 主随手写的（如「3.27 太阳」），
            # 拿它去查只会跑偏；只有真·多 P 合集的分 P 名才值得当歌名用
            _q = (part_title if (part and len(pages) > 1) else "") or info["title"]
            finder = _pool.submit(
                _meta_lookup, _q, "", _dur, 3, ("qq", "itunes", "netease"),
                info["author"], info["title"])
        except Exception:                                  # noqa: BLE001
            finder = None

    # B 站标题通常很脏（【Hi-Res无损】｜《晴天》- 周杰伦 -‘故事的小黄花’），
    # 所以顺序是：人工指定 > 联网查到的最佳候选 > 从标题里抠 > 原标题 / UP 主名
    guessed_title = guess_title(info["title"]) if auto_guess else ""
    guessed_artist = guess_artist(info["title"]) if auto_guess else ""
    final_title = (title or "").strip() or guessed_title or vid_title
    final_artist = ((artist or "").strip() or guessed_artist
                    or (info["author"] or ""))
    final_album = (album or "").strip() or ""

    streams = client.audio_streams(bvid, cid)
    if prefer_lossless:
        pick = streams[0]          # 已按 bandwidth 降序
    else:
        pick = next((s for s in streams if not s["flac"]), streams[-1])

    lossless = is_lossless_source(pick)
    # 文件名里的标记：tag_mode 优先（sq/hq/off），否则按 tag_on + 真实码率
    if tag_mode:
        named_lossless = resolve_lossless(tag_mode, lossless)
        show_tag = tag_enabled(tag_mode)
    else:
        named_lossless = lossless
        show_tag = True if tag_on is None else bool(tag_on)

    os.makedirs(out_dir, exist_ok=True)
    tmpdir = tempfile.mkdtemp(prefix="bimusic-")
    raw = os.path.join(tmpdir, "audio.m4s")

    last = {"t": 0.0}

    def _dl(got, total):
        if progress and (time.time() - last["t"] > 0.15 or (total and got >= total)):
            last["t"] = time.time()
            progress({
                "stage": "download",
                "percent": round(got / total * 100, 1) if total else 0,
                "got": got, "total": total,
            })

    client.download(pick["url"], raw, progress=_dl, cancel=cancel, backup=pick["backup"])

    # 音轨下完了，取并行查询的结果补全歌名 / 歌手 / 专辑 / 封面
    meta_pick = None
    if finder is not None:
        try:
            cands = finder.result(timeout=meta_timeout) or []
        except Exception:                                  # noqa: BLE001
            cands = []
        for c in cands:
            # 分数太低宁可用旧的，也别硬套一个错的
            if c.get("score", 0) >= 100:
                meta_pick = c
                break
    if meta_pick:
        final_title = (title or "").strip() or meta_pick.get("title") or final_title
        final_artist = ((artist or "").strip() or meta_pick.get("artist")
                        or final_artist)
        final_album = (album or "").strip() or meta_pick.get("album") or ""
        if not cover_url and not cover:
            cover_bytes = None
        elif not cover_url and meta_pick.get("cover"):
            cover_url = meta_pick["cover"]        # 用正版专辑封面替掉视频截图
    final_album = (final_album or "").strip() or final_title

    if progress:
        progress({"stage": "convert", "percent": 100})

    cover_bytes = None
    cover_src = None
    if cover_url:
        # 自定义封面：本地路径 或 http(s) 链接
        try:
            if os.path.isfile(os.path.expanduser(cover_url)):
                with open(os.path.expanduser(cover_url), "rb") as f:
                    cover_bytes = f.read()
            else:
                cover_bytes = client.fetch_bytes(cover_url)
            cover_src = cover_url
        except Exception:
            cover_bytes = None
    elif cover and info.get("pic"):
        try:
            cover_bytes = client.fetch_bytes(info["pic"])
            cover_src = info["pic"]
        except Exception:
            cover_bytes = None
    if cover_bytes and len(cover_bytes) < 512:
        cover_bytes = None

    relname = build_relpath(
        subdir=subdir, template=template or DEFAULT_TEMPLATE,
        artist=final_artist, title=final_title, album=final_album,
        up=info["author"], bvid=bvid, part=part,
        fmt=fmt, lossless=named_lossless, tag_on=show_tag,
    )
    dest_dir = os.path.join(out_dir, os.path.dirname(relname)) if os.path.dirname(relname) else out_dir
    os.makedirs(dest_dir, exist_ok=True)
    base = os.path.basename(relname)

    # 同一个视频、同一个歌名、同一种格式，已经下过就别再生成一个「xxx (2).mp3」。
    # 靠标签里的 comment（BV 链接）认身份，而不是靠文件名猜。
    direct = os.path.join(dest_dir, base)
    upgrade = False
    if os.path.exists(direct):
        try:
            old = read_meta(direct)
        except Exception:                                  # noqa: BLE001
            old = {}
        old_title = (old.get("title") or "").strip()
        old_artist = (old.get("artist") or "").strip()
        same_video = bvid in (old.get("comment") or "") and old_title == final_title
        # 不同视频的同一首歌（歌名 + 歌手都对得上）也算重复，
        # 否则一个歌手八个人传，库里就会堆出「晴天 (2)(3)(4)」
        same_song = (not same_video) and old_title == final_title and old_artist == final_artist
        new_br = int(pick.get("bandwidth") or 0)
        old_br = probe_bitrate(direct) if same_song else 0
        # 新源明显更好才覆盖，否则保留原来的
        if same_song and new_br and old_br and new_br > old_br * 1.05:
            upgrade = True
        else:
            same_song = same_song or False

        if same_video or same_song:
            try:
                os.unlink(raw)
                os.rmdir(tmpdir)
            except OSError:
                pass
            if progress:
                progress({"stage": "done", "percent": 100, "path": direct})
            return {
                "path": direct,
                "file_name": base,
                "title": final_title,
                "artist": final_artist,
                "album": final_album,
                "author": info["author"],
                "bvid": bvid,
                "part": part or 1,
                "quality": pick["quality"],
                "codec": pick["codecs"],
                "lossless": lossless,
                "named_lossless": named_lossless,
                "tag": quality_tag(fmt, named_lossless, show_tag),
                "cover_file": None,
                "has_cover": has_cover(direct),
                "size": os.path.getsize(direct),
                "skipped": True,
                "skip_reason": "same_video" if same_video else "same_song",
            }

    if upgrade:
        # 同歌但新源音质更好：先写到临时名，转码成功再顶替旧文件，避免失败时丢歌
        path = direct
        work = direct + ".upgrading" + os.path.splitext(direct)[1]
    else:
        path = unique_path(dest_dir, base)
        work = path

    # ffmpeg 的 -metadata 对 flac 用小写键更稳，mp3 内部会转 ID3
    meta = {
        "title": final_title,
        "vid_title": vid_title,
        "artist": final_artist,
        "album": final_album,
        "comment": f"https://www.bilibili.com/video/{bvid}",
        "date": time.strftime("%Y", time.localtime(info.get("pubdate") or time.time())),
    }

    try:
        # 已经是要的容器 + 没有封面 -> 直接 remux，省一次编码
        if fmt == "m4a" and not cover_bytes and pick["mime"].startswith("audio/mp4"):
            remux_copy(raw, work)
        else:
            transcode(raw, work, fmt, cover_bytes, meta, bitrate)
    finally:
        try:
            os.unlink(raw)
            os.rmdir(tmpdir)
        except OSError:
            pass

    # 另存一份 cover.jpg，数播 / 老播放器 / DLNA 都认这个
    cover_file = None
    if save_cover and cover_bytes:
        try:
            cover_file = write_cover_file(cover_bytes, os.path.dirname(path))
        except OSError:
            cover_file = None

    if upgrade:
        try:
            os.replace(work, path)
        except OSError:
            path = work

    _fix_modes(path, os.path.dirname(path), cover_file)

    if progress:
        progress({"stage": "done", "percent": 100, "path": path})

    return {
        "path": path,
        "file_name": os.path.basename(path),
        "title": final_title,
        "artist": final_artist,
        "album": final_album,
        "author": info["author"],
        "bvid": bvid,
        "part": part or 1,
        "quality": pick["quality"],
        "codec": pick["codecs"],
        "lossless": lossless,
        "named_lossless": named_lossless,
        "tag": quality_tag(fmt, named_lossless, show_tag),
        "cover_file": cover_file,
        "has_cover": bool(cover_bytes),
        "size": os.path.getsize(path),
    }


def download_url(client: BiliClient, url_or_bvid: str, **kw) -> dict:
    bvid = parse_bvid(url_or_bvid)
    if not bvid:
        raise BiliError("无法从输入中识别 bvid，请贴完整视频链接或 BV 号")
    return download_song(client, bvid, **kw)
