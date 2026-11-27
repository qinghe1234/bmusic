#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""ffmpeg 封装：把 DASH 音轨转成 mp3 / m4a / flac / wav，并写入元数据与封面。"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import tempfile

FFMPEG_CANDIDATES = [
    os.environ.get("FFMPEG", ""),
    "/opt/homebrew/bin/ffmpeg",
    "/usr/local/bin/ffmpeg",
    "/usr/bin/ffmpeg",
]


def ffmpeg_bin() -> str:
    for c in FFMPEG_CANDIDATES:
        if c and os.path.isfile(c) and os.access(c, os.X_OK):
            return c
    found = shutil.which("ffmpeg")
    if found:
        return found
    raise RuntimeError("未找到 ffmpeg，请先安装：brew install ffmpeg")


def probe_duration(path: str) -> float:
    ff = ffmpeg_bin()
    ffprobe = os.path.join(os.path.dirname(ff), "ffprobe")
    if not os.path.isfile(ffprobe):
        ffprobe = shutil.which("ffprobe") or ""
    if not ffprobe:
        return 0.0
    try:
        out = subprocess.run(
            [ffprobe, "-v", "error", "-show_entries", "format=duration",
             "-of", "default=nw=1:nk=1", path],
            capture_output=True, text=True, timeout=30,
        )
        return float((out.stdout or "0").strip() or 0)
    except Exception:
        return 0.0


def probe_bitrate(path: str) -> int:
    """返回音频码率（bps），读不到返回 0。用来判断已存在的文件是否已经够好。"""
    probe = _ffprobe_bin()
    if not probe:
        return 0
    try:
        out = subprocess.run(
            [probe, "-v", "error", "-show_entries", "format=bit_rate",
             "-of", "default=nw=1:nk=1", path],
            capture_output=True, text=True, timeout=20,
        )
        raw = (out.stdout or "").strip().splitlines()
        return int(float(raw[0])) if raw and raw[0] else 0
    except Exception:
        return 0


SUPPORTED_FORMATS = ("mp3", "m4a", "flac", "wav", "aac", "opus")


def transcode(src: str, dst: str, fmt: str = "mp3",
              cover_bytes: bytes | None = None,
              meta: dict | None = None,
              bitrate: str = "320k") -> str:
    """把 src 转成 dst。fmt ∈ SUPPORTED_FORMATS。返回 dst。"""
    ff = ffmpeg_bin()
    fmt = fmt.lower()
    meta = {k: v for k, v in (meta or {}).items() if v}

    tmp_cover = None
    if cover_bytes:
        fd, tmp_cover = tempfile.mkstemp(suffix=".jpg")
        with os.fdopen(fd, "wb") as f:
            f.write(cover_bytes)

    try:
        cmd = [ff, "-y", "-hide_banner", "-loglevel", "error", "-i", src]
        if tmp_cover:
            cmd += ["-i", tmp_cover, "-map", "0:a", "-map", "1:v"]

        # 编码参数
        if fmt == "mp3":
            cmd += ["-c:a", "libmp3lame", "-b:a", bitrate]
            if tmp_cover:
                cmd += ["-c:v", "mjpeg", "-disposition:v", "attached_pic"]
            cmd += ["-id3v2_version", "3", "-write_id3v1", "1"]
        elif fmt == "m4a":
            cmd += ["-c:a", "aac", "-b:a", bitrate, "-movflags", "+faststart"]
            if tmp_cover:
                cmd += ["-c:v", "mjpeg", "-disposition:v", "attached_pic"]
        elif fmt == "aac":
            cmd += ["-c:a", "aac", "-b:a", bitrate, "-f", "adts"]
        elif fmt == "flac":
            cmd += ["-c:a", "flac", "-compression_level", "8"]
            if tmp_cover:
                cmd += ["-c:v", "copy", "-disposition:v", "attached_pic"]
        elif fmt == "wav":
            cmd += ["-c:a", "pcm_s16le"]
        elif fmt == "opus":
            cmd += ["-c:a", "libopus", "-b:a", "192k"]
        else:
            raise ValueError(f"不支持的格式: {fmt}")

        # 元数据
        for k, v in meta.items():
            cmd += ["-metadata", f"{k}={v}"]

        cmd.append(dst)
        p = subprocess.run(cmd, capture_output=True, text=True)
        if p.returncode != 0:
            raise RuntimeError(f"ffmpeg 转码失败: {(p.stderr or '').strip()[:500]}")
        if not os.path.exists(dst) or os.path.getsize(dst) < 1024:
            raise RuntimeError("转码产物为空")
        return dst
    finally:
        if tmp_cover and os.path.exists(tmp_cover):
            os.unlink(tmp_cover)


def remux_copy(src: str, dst: str) -> str:
    """无重编码直通（m4s -> m4a 容器），最快。"""
    ff = ffmpeg_bin()
    p = subprocess.run(
        [ff, "-y", "-hide_banner", "-loglevel", "error", "-i", src,
         "-c", "copy", "-movflags", "+faststart", dst],
        capture_output=True, text=True,
    )
    if p.returncode != 0:
        raise RuntimeError((p.stderr or "").strip()[:400])
    return dst


# --------------------------------------------------------------- 标签与封面
def _ffprobe_bin() -> str:
    ff = ffmpeg_bin()
    cand = os.path.join(os.path.dirname(ff), "ffprobe")
    if os.path.isfile(cand):
        return cand
    return shutil.which("ffprobe") or ""


def read_meta(path: str) -> dict:
    """读现有标签（小写 key）。失败返回空 dict。"""
    probe = _ffprobe_bin()
    if not probe:
        return {}
    try:
        p = subprocess.run(
            [probe, "-v", "error", "-show_entries", "format_tags",
             "-of", "json", path],
            capture_output=True, text=True, timeout=30,
        )
        data = json.loads(p.stdout or "{}")
        tags = (data.get("format") or {}).get("tags") or {}
        return {str(k).lower(): v for k, v in tags.items()}
    except Exception:
        return {}


def has_cover(path: str) -> bool:
    probe = _ffprobe_bin()
    if not probe:
        return False
    try:
        p = subprocess.run(
            [probe, "-v", "error", "-select_streams", "v",
             "-show_entries", "stream=codec_name", "-of", "csv=p=0", path],
            capture_output=True, text=True, timeout=30,
        )
        return bool((p.stdout or "").strip())
    except Exception:
        return False


def extract_cover(path: str) -> bytes | None:
    """把已嵌入的封面抽成 bytes，没有就返回 None。"""
    ff = ffmpeg_bin()
    fd, tmp = tempfile.mkstemp(suffix=".jpg")
    os.close(fd)
    try:
        p = subprocess.run(
            [ff, "-y", "-hide_banner", "-loglevel", "error", "-i", path,
             "-map", "0:v:0", "-frames:v", "1", "-f", "image2", tmp],
            capture_output=True, text=True, timeout=60,
        )
        if p.returncode != 0 or not os.path.exists(tmp):
            return None
        with open(tmp, "rb") as f:
            data = f.read()
        return data if len(data) > 512 else None
    except Exception:
        return None
    finally:
        if os.path.exists(tmp):
            os.unlink(tmp)


def write_cover_file(cover_bytes: bytes, directory: str,
                     name: str = "cover.jpg") -> str:
    """把封面另存成目录里的 cover.jpg（播放器/数播常用）。"""
    os.makedirs(directory, exist_ok=True)
    path = os.path.join(directory, name)
    with open(path, "wb") as f:
        f.write(cover_bytes)
    return path


def retag(src: str, meta: dict | None = None,
          cover_bytes: bytes | None = None,
          dst: str | None = None) -> str:
    """只改标签/封面，音频流原样复制（-c copy），不重新编码。

    cover_bytes 给了就替换封面；没给则保留原封面。
    """
    ff = ffmpeg_bin()
    ext = os.path.splitext(src)[1] or ".mp3"
    out = dst or (src + ".retag" + ext)
    tmp_cover = None

    cmd = [ff, "-y", "-hide_banner", "-loglevel", "error", "-i", src]
    if cover_bytes:
        fd, tmp_cover = tempfile.mkstemp(suffix=".jpg")
        with os.fdopen(fd, "wb") as f:
            f.write(cover_bytes)
        cmd += ["-i", tmp_cover, "-map", "0:a", "-map", "1:v",
                "-c", "copy", "-disposition:v", "attached_pic"]
    else:
        cmd += ["-map", "0", "-c", "copy"]

    if ext.lower() in (".m4a", ".mp4", ".aac"):
        cmd += ["-movflags", "+faststart"]
    if ext.lower() == ".mp3":
        cmd += ["-id3v2_version", "3", "-write_id3v1", "1"]

    for k, v in (meta or {}).items():
        if v:
            cmd += ["-metadata", f"{k}={v}"]

    cmd.append(out)
    try:
        p = subprocess.run(cmd, capture_output=True, text=True)
        if p.returncode != 0:
            raise RuntimeError(f"改写标签失败: {(p.stderr or '').strip()[:400]}")
        if not os.path.exists(out) or os.path.getsize(out) < 1024:
            raise RuntimeError("改写标签产物为空")
        if out != src:
            os.replace(out, src)
        return src
    finally:
        if tmp_cover and os.path.exists(tmp_cover):
            os.unlink(tmp_cover)
        if out != src and os.path.exists(out):
            os.unlink(out)
