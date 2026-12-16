#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""本地网页界面：搜索 → 勾选 → 一键下载。

    python3 bmusic/cli.py ui          # 或者 python3 -m bmusic.server
    然后浏览器打开 http://127.0.0.1:8770
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import threading
import time
import urllib.request
import uuid
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

_HERE = os.path.dirname(os.path.abspath(__file__))
_ROOT = os.path.dirname(_HERE)
if _ROOT not in sys.path:
    sys.path.insert(0, _ROOT)

from bmusic.bili import (                            # noqa: E402
    REFERER, UA, BiliClient, BiliError, config_path, configured_sessdata,
    extract_url, load_config, parse_bvid, parse_page, resolve_short_link,
    save_config, update_config,
)
from bmusic.convert import (extract_cover, has_cover, probe_duration,  # noqa: E402
                            read_meta, retag, write_cover_file)
from bmusic.downloader import download_song, unique_path          # noqa: E402
from bmusic.metadata import cover_bytes as fetch_cover_bytes      # noqa: E402
from bmusic.metadata import lookup as meta_lookup                 # noqa: E402
from bmusic.naming import (DEFAULT_TEMPLATE, build_relpath,       # noqa: E402
                           guess_artist, guess_title, is_lossless_source,
                           quality_tag, safe_filename)

HOST = os.environ.get("BMUSIC_HOST", "127.0.0.1")
PORT = int(os.environ.get("BMUSIC_PORT", "8770"))
OUT_DIR = os.path.expanduser(os.environ.get("BMUSIC_OUT", os.path.join(os.path.expanduser("~"), "Music", "bilibili")))
WORKERS = int(os.environ.get("BMUSIC_WORKERS", "3"))

CLIENT = BiliClient(sessdata=configured_sessdata())


def host_path(p: str) -> str:
    """把容器里的 /music/... 翻成宿主机上看得见的路径（BMUSIC_HOST_PATH 配置时生效）。"""
    if not p:
        return ""
    pre = (os.environ.get("BMUSIC_HOST_PATH") or _CFG.get("host_path") or "").rstrip("/")
    if pre and p.startswith("/music"):
        return pre + p[len("/music"):]
    return p


def _pic_url(u: str) -> str:
    """B 站封面有时是 //i0.hdslb.com/... 这种协议相对地址。"""
    if not u:
        return ""
    return "https:" + u if u.startswith("//") else u


def _to_sec(v) -> int:
    """把 "4:30" / "1:02:03" / 270 这类时长统一成秒。"""
    if isinstance(v, (int, float)):
        return int(v)
    s = str(v or "0").strip()
    try:
        if ":" in s:
            total = 0
            for part in s.split(":"):
                total = total * 60 + int(float(part or 0))
            return total
        return int(float(s or 0))
    except (TypeError, ValueError):
        return 0


def _check_login() -> dict:
    """探测当前登录态，供页面显示。失败不抛异常。"""
    info = {"logged_in": False, "uname": None, "vip": False}
    if "SESSDATA" not in CLIENT.cookie_header():
        return info
    try:
        d = CLIENT._request("https://api.bilibili.com/x/web-interface/nav", auth=True)
        data = d.get("data") or {}
        if data.get("isLogin"):
            info["logged_in"] = True
            info["uname"] = data.get("uname")
            info["vip"] = bool(data.get("vipStatus"))
        else:
            info["error"] = "SESSDATA 已失效"
    except BiliError as e:
        info["error"] = str(e)
    except Exception as e:                              # noqa: BLE001
        info["error"] = f"{type(e).__name__}: {e}"
    return info


LOGIN = _check_login()

# 命名默认值，config.json 里的同名键可以改
_CFG = load_config()
EXTS = (".mp3", ".flac", ".m4a", ".wav", ".aac", ".opus", ".ogg")

NAMING = {
    "template": _CFG.get("template") or DEFAULT_TEMPLATE,
    "subdir": _CFG.get("subdir") or "artist",
    "tag_mode": _CFG.get("tag_mode") or "auto",   # auto|sq|hq|off
    "save_cover": bool(_CFG.get("save_cover", False)),
    "auto_guess": bool(_CFG.get("auto_guess", True)),
}


def _tag_on(tag_mode: str) -> bool:
    return tag_mode != "off"


def _forced_lossless(tag_mode: str, real_lossless: bool) -> bool:
    """tag_mode: auto=按源判断, sq=一律 _SQ, hq=一律 _HQ, off=不加"""
    if tag_mode == "sq":
        return True
    if tag_mode == "hq":
        return False
    return real_lossless
POOL = ThreadPoolExecutor(max_workers=WORKERS, thread_name_prefix="dl")
TASKS: dict[str, dict] = {}
TASKS_LOCK = threading.Lock()

# 试听用的音轨地址缓存：B 站给的 m4s 链接有效期约 2 小时，
# 但每次点播放都重新请求 playurl 太慢，缓存 20 分钟足够。
_STREAMS: dict[str, dict] = {}
_STREAMS_LOCK = threading.Lock()
_STREAM_TTL = 1200


def _stream_info(bvid: str, cid: str, q: str = "") -> dict:
    """拿（并缓存）某个视频的最高音轨地址。q 可指定清晰度 id。"""
    key = f"{bvid}:{cid}:{q}"
    now = time.time()
    with _STREAMS_LOCK:
        hit = _STREAMS.get(key)
        if hit and hit["exp"] > now:
            return hit

    streams = CLIENT.audio_streams(bvid, int(cid))
    pick = streams[0]
    if q:
        for s in streams:
            if str(s["id"]) == q:
                pick = s
                break
    info = {
        "id": pick["id"],
        "url": pick["url"],
        "backup": pick.get("backup") or [],
        "quality": pick["quality"],
        "codecs": pick["codecs"],
        "mime": pick["mime"],
        "bandwidth": pick["bandwidth"],
        "exp": now + _STREAM_TTL,
    }
    with _STREAMS_LOCK:
        _STREAMS[key] = info
    return info



def _open_in_file_manager(path: str, select: bool = False) -> bool:
    """在桌面环境里定位文件。容器/无 GUI 环境下返回 False，由前端提示路径。"""
    import shutil as _sh
    try:
        if sys.platform == "darwin" and _sh.which("open"):
            cmd = ["open", "-R", path] if select else ["open", path]
        elif _sh.which("xdg-open"):
            cmd = ["xdg-open", os.path.dirname(path) if select else path]
        elif _sh.which("explorer"):
            cmd = ["explorer", "/select,", path] if select else ["explorer", path]
        else:
            return False
        subprocess.run(cmd, check=False, timeout=5,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return True
    except (OSError, subprocess.SubprocessError):
        return False


def _save_naming():
    """把命名设置写回 config.json（位置见 bili.config_path）。"""
    try:
        update_config(**NAMING)
    except OSError:
        pass


# --------------------------------------------------------------------- 任务
def _new_task(item: dict, fmt: str) -> dict:
    tid = uuid.uuid4().hex[:10]
    task = {
        "id": tid,
        "bvid": item.get("bvid"),
        "part": item.get("part") or 1,
        "title": item.get("title") or item.get("bvid"),
        "author": item.get("author") or "",
        "up_name": item.get("author") or "",
        "format": fmt,
        "artist": item.get("artist") or "",
        "album": item.get("album") or "",
        "custom_title": item.get("custom_title") or "",
        "file_name": "",
        "lossless": False,
        "has_cover": False,
        "cover_file": "",
        "status": "排队中",
        "stage": "queue",
        "percent": 0,
        "got": 0,
        "total": 0,
        "size": 0,
        "path": "",
        "error": "",
        "created": time.time(),
    }
    with TASKS_LOCK:
        TASKS[tid] = task
    return task


def _update(tid: str, **kw):
    with TASKS_LOCK:
        if tid in TASKS:
            TASKS[tid].update(kw)


def _run_task(tid: str):
    with TASKS_LOCK:
        task = dict(TASKS.get(tid) or {})
    if not task:
        return

    def progress(state: dict):
        stage = state.get("stage")
        if stage == "download":
            _update(tid, status="下载中", stage="download",
                    percent=state.get("percent") or 0,
                    got=state.get("got") or 0, total=state.get("total") or 0)
        elif stage == "convert":
            _update(tid, status="转码中", stage="convert", percent=100)
        elif stage == "info":
            _update(tid, status="解析中", stage="info")

    try:
        _update(tid, status="解析中")
        res = download_song(
            CLIENT, task["bvid"], out_dir=OUT_DIR, fmt=task["format"],
            progress=progress, part=task.get("part") or None,
            artist=task.get("artist") or None,
            title=task.get("custom_title") or None,
            album=task.get("album") or None,
            cover_url=task.get("cover_url") or None,
            save_cover=task.get("save_cover", NAMING["save_cover"]),
            template=NAMING["template"],
            tag_mode=NAMING["tag_mode"],
            subdir=NAMING["subdir"],
            auto_guess=NAMING.get("auto_guess", True),
        )
        _skip_note = ""
        if res.get("skipped"):
            _skip_note = ("同歌已在库里，保留原文件（音质不更低）"
                          if res.get("skip_reason") == "same_song"
                          else "同视频同歌名，已在库里，没有重复下载")
        _update(tid, status="已存在" if res.get("skipped") else "完成",
                stage="done", percent=100,
                note=_skip_note,
                size=res["size"], path=res["path"],
                file_name=res["file_name"], artist=res["artist"],
                up_name=res.get("author") or "", author=res.get("author") or "",
                album=res["album"], title=res["title"],
                quality=res["quality"], codec=res["codec"],
                lossless=res["lossless"], has_cover=res["has_cover"],
                cover_file=res.get("cover_file") or "",
                vid_title=res.get("vid_title") or res["title"],
                duration=round(probe_duration(res["path"]) or 0))
    except BiliError as e:
        _update(tid, status="失败", stage="error", error=str(e))
    except Exception as e:
        _update(tid, status="失败", stage="error", error=f"{type(e).__name__}: {e}")


def apply_retag(tid: str = "", artist: str = "", title: str = "",
                album: str = "", cover_url: str = "",
                path: str = "") -> dict:
    """改写标签 + 按当前命名规则改名 + 换封面。返回 {ok, task|error}。

    传 tid 时改的是任务里那个文件；直接传 path 时改任意文件（用于整理老库）。
    """
    with TASKS_LOCK:
        t = dict(TASKS.get(tid) or {}) if tid else {}
    if path:
        if not os.path.exists(path):
            return {"ok": False, "error": "文件不存在"}
        t.setdefault("path", path)
        t.setdefault("lossless", False)
    if not t or not t.get("path") or not os.path.exists(t["path"]):
        return {"ok": False, "error": "文件不存在"}

    path = t["path"]
    old = read_meta(path)
    artist = (artist or t.get("artist") or old.get("artist")
              or t.get("author") or "").strip()
    title = (title or t.get("title") or old.get("title") or "").strip()
    album = (album or t.get("album") or old.get("album") or title).strip()
    fmt = os.path.splitext(path)[1].lstrip(".").lower()

    # 新封面：http(s) 链接或本地绝对路径；不给就保留原封面
    cover_bytes = None
    cu = (cover_url or "").strip()
    if cu:
        try:
            if os.path.isfile(os.path.expanduser(cu)):
                with open(os.path.expanduser(cu), "rb") as f:
                    cover_bytes = f.read()
            else:
                # 封面可能来自 QQ 音乐 / iTunes / B 站，先按通用方式抓
                cover_bytes = fetch_cover_bytes(cu) or CLIENT.fetch_bytes(cu)
        except Exception as e:                            # noqa: BLE001
            return {"ok": False, "error": f"封面获取失败：{e}"}
        if cover_bytes and len(cover_bytes) < 512:
            return {"ok": False, "error": "封面文件太小，不像图片"}

    try:
        retag(path, {"title": title, "artist": artist, "album": album}, cover_bytes)
    except Exception as e:                                # noqa: BLE001
        return {"ok": False, "error": f"改写标签失败：{e}"}

    # 按当前命名规则算出新路径（艺术家变了目录也跟着变）
    relname = build_relpath(
        subdir=NAMING["subdir"], template=NAMING["template"],
        artist=artist, title=title, album=album,
        up=t.get("author") or "", bvid=t.get("bvid") or "",
        part=t.get("part") or None, fmt=fmt,
        lossless=_forced_lossless(NAMING["tag_mode"], bool(t.get("lossless"))),
        tag_on=_tag_on(NAMING["tag_mode"]),
    )
    sub = os.path.dirname(relname)
    dest_dir = os.path.join(OUT_DIR, sub) if sub else OUT_DIR
    os.makedirs(dest_dir, exist_ok=True)

    old_dir = os.path.dirname(path)

    def _strip_dup(fn: str) -> str:
        """去掉 unique_path 加的「 (2)」「 (3)」后缀，用来判断名字是不是已经对了。"""
        base, ext = os.path.splitext(fn)
        return re.sub(r"\s*\(\d+\)$", "", base) + ext

    target = os.path.join(dest_dir, os.path.basename(relname))
    same = (os.path.abspath(target) == os.path.abspath(path) or
            (os.path.abspath(dest_dir) == os.path.abspath(old_dir) and
             _strip_dup(os.path.basename(path)) == os.path.basename(relname)))
    if not same:
        newpath = unique_path(dest_dir, os.path.basename(relname))
        os.replace(path, newpath)
        path = newpath

    # 旧目录空了、或只剩一张给别人用的 cover.jpg，就收掉，别留空壳
    if old_dir != os.path.dirname(path) and old_dir.startswith(OUT_DIR):
        try:
            left = set(os.listdir(old_dir))
            if not left or left <= {"cover.jpg", ".DS_Store", "._cover.jpg"}:
                for junk in left:
                    if junk in ("cover.jpg", ".DS_Store", "._cover.jpg"):
                        os.remove(os.path.join(old_dir, junk))
                os.rmdir(old_dir)
        except OSError:
            pass

    cover_file = t.get("cover_file") or ""
    if NAMING["save_cover"]:
        cb = cover_bytes or (extract_cover(path) if has_cover(path) else None)
        if cb:
            try:
                cover_file = write_cover_file(cb, os.path.dirname(path))
            except OSError:
                pass

    _update(tid, path=path, file_name=os.path.basename(path),
            title=title, artist=artist, album=album,
            has_cover=has_cover(path), cover_file=cover_file)
    if tid:
        with TASKS_LOCK:
            snapshot = dict(TASKS.get(tid) or {})
    else:
        snapshot = {"path": path, "file_name": os.path.basename(path),
                    "title": title, "artist": artist, "album": album}
    return {"ok": True, "task": snapshot}


# --------------------------------------------------------------------- HTTP
class Handler(BaseHTTPRequestHandler):
    server_version = "bmusic/1.0"

    def log_message(self, fmt, *args):  # 安静点
        if os.environ.get("BMUSIC_VERBOSE"):
            sys.stderr.write("%s - %s\n" % (self.address_string(), fmt % args))

    # -- helpers
    def _json(self, obj, code=200):
        body = json.dumps(obj, ensure_ascii=False).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def _html(self, path):
        try:
            with open(path, "rb") as f:
                body = f.read()
        except OSError:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    # -- GET
    def do_GET(self):
        u = urlparse(self.path)
        qs = parse_qs(u.query)

        if u.path in ("/", "/index.html"):
            return self._html(os.path.join(_HERE, "web", "index.html"))

        if u.path == "/api/preview":
            # 点播放时先调这个：拿到可直接塞给 <audio> 的流地址
            bvid = (qs.get("bvid") or [""])[0].strip()
            if not bvid:
                return self._json({"error": "缺少 bvid"}, 400)
            part_raw = (qs.get("part") or [""])[0].strip()
            q = (qs.get("q") or [""])[0].strip()
            try:
                info = CLIENT.video(bvid)
                pages = info.get("pages") or []
                cid = ""
                if part_raw.isdigit() and pages:
                    pg = next((x for x in pages if x.get("page") == int(part_raw)), None)
                    cid = str((pg or {}).get("cid") or "")
                if not cid and pages:
                    cid = str(pages[0]["cid"])
                if not cid:
                    return self._json({"error": "拿不到 cid"}, 502)
                st = _stream_info(bvid, cid, q)
            except BiliError as exc:
                return self._json({"error": str(exc)}, 502)
            return self._json({
                "bvid": bvid,
                "cid": cid,
                "title": info.get("title") or "",
                "author": info.get("author") or "",
                "pic": _pic_url(info.get("pic") or ""),
                "duration": _to_sec(info.get("duration")),
                "quality": st["quality"],
                "codecs": st["codecs"],
                "src": "/api/stream?bvid=%s&cid=%s&q=%s" % (bvid, cid, st["id"]),
            })

        if u.path == "/api/stream":
            my_bvid = (qs.get("bvid") or [""])[0].strip()
            my_cid = (qs.get("cid") or [""])[0].strip()
            my_q = (qs.get("q") or [""])[0].strip()
            if not (my_bvid and my_cid):
                return self._json({"error": "缺少 bvid 或 cid"}, 400)
            try:
                st = _stream_info(my_bvid, my_cid, my_q)
            except BiliError as exc:
                return self._json({"error": str(exc)}, 502)
            return self._relay(st["url"], st.get("backup") or [], st["mime"])

        if u.path == "/api/img":
            # 浏览器直连 B 站图床会被防盗链拦（Referer 是本站地址就回 403），
            # 所以由服务端带着正确的 Referer 取图，再转发给页面。
            raw = (qs.get("url") or [""])[0].strip()
            if not raw:
                return self._json({"error": "缺少 url 参数"}, 400)
            if raw.startswith("//"):
                raw = "https:" + raw
            elif raw.startswith("http://"):
                raw = "https://" + raw[7:]
            host = (urlparse(raw).hostname or "").lower()
            allowed = ("hdslb.com", "bilibili.com", "gtimg.cn", "qq.com",
                       "126.net", "bilivideo.com")
            if not any(host == a or host.endswith("." + a) for a in allowed):
                return self._json({"error": "不支持的图片来源"}, 403)
            w = (qs.get("w") or [""])[0]
            if w.isdigit() and "hdslb.com" in host:
                raw = "%s@%dw_%dh_1c.webp" % (raw, int(w), int(w) * 9 // 16)
            try:
                blob = CLIENT.fetch_bytes(raw)
            except Exception as exc:                       # noqa: BLE001
                return self._json({"error": "取图失败: %s" % exc}, 502)
            if not blob:
                return self._json({"error": "图片为空"}, 502)
            self.send_response(200)
            self.send_header("Content-Type",
                             "image/webp" if raw.endswith(".webp") else "image/jpeg")
            self.send_header("Content-Length", str(len(blob)))
            self.send_header("Cache-Control", "public, max-age=86400")
            self.end_headers()
            self.wfile.write(blob)
            return

        if u.path == "/api/search":
            keyword = (qs.get("q") or [""])[0].strip()
            if not keyword:
                return self._json({"error": "缺少 q 参数"}, 400)
            page = int((qs.get("page") or ["1"])[0])
            order = (qs.get("order") or [""])[0]
            try:
                r = CLIENT.search(keyword, page=page, page_size=20, order=order)
                return self._json(r)
            except BiliError as e:
                return self._json({"error": str(e)}, 502)

        if u.path == "/api/tasks":
            with TASKS_LOCK:
                items = [dict(t) for t in
                         sorted(TASKS.values(), key=lambda x: -x["created"])]
            for it in items:
                it["host_path"] = host_path(it.get("path") or "")
            return self._json({"items": items, "out_dir": OUT_DIR,
                               "out_dir_host": host_path(OUT_DIR)})

        if u.path == "/api/file":
            tid = (qs.get("id") or [""])[0]
            with TASKS_LOCK:
                t = TASKS.get(tid)
            if not t or not t.get("path") or not os.path.exists(t["path"]):
                return self._json({"error": "文件不存在"}, 404)
            return self._send_file(t["path"])

        if u.path == "/api/resolve":
            text = (qs.get("url") or [""])[0].strip()
            if not text:
                return self._json({"error": "缺少 url"}, 400)
            try:
                bvid = parse_bvid(text)
                page = parse_page(text)
                url = extract_url(text)
                # 没有 BV 号但给了链接 -> 当作短链跟随跳转
                if not bvid and url:
                    real = resolve_short_link(url)
                    bvid = parse_bvid(real)
                    page = page or parse_page(real)
                if not bvid:
                    return self._json({"error": "没从输入里找到 BV 号"}, 400)
                v = CLIENT.video(bvid)
                return self._json({
                    "bvid": bvid, "page": page,
                    "title": v["title"], "author": v["author"],
                    "pic": v["pic"], "pages": v["pages"], "cid": v["cid"],
                    "duration": v["duration"],
                })
            except BiliError as e:
                return self._json({"error": str(e)}, 502)

        if u.path == "/api/pages":
            bvid = (qs.get("bvid") or [""])[0].strip()
            if not bvid:
                return self._json({"error": "缺少 bvid"}, 400)
            try:
                v = CLIENT.video(bvid)
                return self._json({
                    "bvid": bvid, "title": v["title"], "author": v["author"],
                    "pic": v["pic"], "pages": v["pages"], "cid": v["cid"],
                })
            except BiliError as e:
                return self._json({"error": str(e)}, 502)

        if u.path == "/api/lookup":
            title = (qs.get("title") or [""])[0].strip()
            artist = (qs.get("artist") or [""])[0].strip()
            dur = (qs.get("duration") or ["0"])[0]
            bvid = (qs.get("bvid") or [""])[0].strip()
            qid = (qs.get("id") or [""])[0].strip()
            dur_i = _to_sec(dur)

            # 已经下好的任务：直接用文件真实时长，比视频总时长准得多
            if qid:
                with TASKS_LOCK:
                    task = dict(TASKS.get(qid) or {})
                if task.get("path") and os.path.exists(task["path"]):
                    real = probe_duration(task["path"])
                    if real:
                        dur_i = int(round(real))
                    title = title or task.get("vid_title") or task.get("title") or ""
                    # 任务里存的 artist 往往只是 UP 主名，不是真歌手；
                    # 交给 meta_lookup 从标题里自己猜更准
                    bvid = bvid or task.get("bvid") or ""

            # 只给了 BV 号时自己把标题和时长补上
            if bvid and not title:
                try:
                    v = CLIENT.video(bvid)
                    title = v.get("title") or ""
                    dur_i = dur_i or _to_sec(v.get("duration"))
                except BiliError:
                    pass

            if not title:
                return self._json({"error": "缺少标题"}, 400)

            # UP 主名只做「软加分」：很多音乐区 UP 主就是歌手本人，
            # 名字对得上说明是原唱，不是翻唱；但它不作搜索词（多数 UP 主只是搬运工）
            up = ""
            if qid:
                with TASKS_LOCK:
                    _t = TASKS.get(qid) or {}
                    up = _t.get("up_name") or _t.get("author") or ""
            items = meta_lookup(title, artist, dur_i, limit=12, up_name=up)
            return self._json({
                "items": items,
                "query": {"title": title, "artist": artist, "duration": dur_i},
            })

        if u.path == "/api/guess":
            raw = (qs.get("title") or [""])[0]
            return self._json({"title": guess_title(raw), "artist": guess_artist(raw)})

        if u.path == "/api/cover":
            tid = (qs.get("id") or [""])[0]
            with TASKS_LOCK:
                t = dict(TASKS.get(tid) or {})
            if not t or not t.get("path") or not os.path.exists(t["path"]):
                return self._json({"error": "文件不存在"}, 404)
            cb = extract_cover(t["path"])
            if not cb:
                return self._json({"error": "没有封面"}, 404)
            self.send_response(200)
            self.send_header("Content-Type", "image/jpeg")
            self.send_header("Content-Length", str(len(cb)))
            self.send_header("Cache-Control", "max-age=300")
            self.end_headers()
            self.wfile.write(cb)
            return

        if u.path == "/api/config":
            return self._json({"out_dir": OUT_DIR, "workers": WORKERS,
                               "format": load_config().get("format", "mp3"),
                               "naming": NAMING, **LOGIN})

        self.send_error(404)

    def _relay(self, url, backups, mime):
        """把 B 站 CDN 的音轨流原样转给浏览器，透传 Range 以支持拖动进度条。"""
        headers = {"User-Agent": UA, "Referer": REFERER, "Accept": "*/*"}
        rng = self.headers.get("Range")
        if rng:
            headers["Range"] = rng

        resp = None
        last = None
        for u in [url] + list(backups or []):
            try:
                req = urllib.request.Request(u, headers=headers)
                resp = CLIENT._opener.open(req, timeout=30)
                break
            except Exception as exc:                       # noqa: BLE001
                last = exc
                resp = None
        if resp is None:
            return self._json({"error": "取音轨失败: %s" % last}, 502)

        try:
            self.send_response(resp.status)
            ctype = resp.headers.get("Content-Type") or mime or "audio/mp4"
            self.send_header("Content-Type", ctype)
            for name in ("Content-Length", "Content-Range"):
                val = resp.headers.get(name)
                if val:
                    self.send_header(name, val)
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            while True:
                chunk = resp.read(65536)
                if not chunk:
                    break
                self.wfile.write(chunk)
        except (BrokenPipeError, ConnectionResetError):
            pass            # 用户拖进度条/关页面，正常现象
        finally:
            try:
                resp.close()
            except Exception:                              # noqa: BLE001
                pass

    def _send_file(self, path):
        size = os.path.getsize(path)
        self.send_response(200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Disposition",
                         "attachment; filename*=UTF-8''" + _q(os.path.basename(path)))
        self.send_header("Content-Length", str(size))
        self.end_headers()
        with open(path, "rb") as f:
            while True:
                chunk = f.read(262144)
                if not chunk:
                    break
                self.wfile.write(chunk)

    # -- POST
    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(length) if length else b"{}"
        try:
            data = json.loads(raw.decode("utf-8") or "{}")
        except Exception:
            return self._json({"error": "请求体不是合法 JSON"}, 400)

        u = urlparse(self.path)

        if u.path == "/api/login":
            global CLIENT, LOGIN
            sess = (data.get("sessdata") or "").strip()
            try:
                if sess:
                    # 先在临时客户端上验证，通过后才落盘，避免把有效 cookie 写坏
                    probe = BiliClient(sessdata=sess)
                    try:
                        pd = probe._request(
                            "https://api.bilibili.com/x/web-interface/nav", auth=True)
                    except BiliError as e:
                        return self._json({"ok": False, "error": str(e)}, 400)
                    pdata = pd.get("data") or {}
                    if not pdata.get("isLogin"):
                        return self._json({"ok": False, "error": "SESSDATA 无效或已过期"}, 400)

                    update_config(sessdata=sess)
                    CLIENT = probe
                    LOGIN = _check_login()
                else:
                    # 传空串 = 退出登录
                    _c = load_config()
                    _c.pop("sessdata", None)
                    save_config(_c)
                    CLIENT = BiliClient(sessdata=None)
                    LOGIN = _check_login()
                return self._json({"ok": True, **LOGIN})
            except OSError as e:
                return self._json({"ok": False, "error": str(e)}, 500)

        if u.path == "/api/download":
            items = data.get("items") or []
            fmt = (data.get("format") or "mp3").lower()
            if not items:
                return self._json({"error": "没有选中任何条目"}, 400)

            # 命名设置随请求更新并落盘，下次打开还记得
            dirty = False
            if data.get("tag_mode") in ("auto", "sq", "hq", "off"):
                if NAMING["tag_mode"] != data["tag_mode"]:
                    NAMING["tag_mode"] = data["tag_mode"]; dirty = True
            if data.get("subdir") in ("artist", "none"):
                if NAMING["subdir"] != data["subdir"]:
                    NAMING["subdir"] = data["subdir"]; dirty = True
            if data.get("template"):
                if NAMING["template"] != data["template"]:
                    NAMING["template"] = data["template"]; dirty = True
            if "save_cover" in data:
                sc = bool(data["save_cover"])
                if NAMING["save_cover"] != sc:
                    NAMING["save_cover"] = sc; dirty = True
            if "auto_guess" in data:
                ag = bool(data["auto_guess"])
                if NAMING.get("auto_guess") != ag:
                    NAMING["auto_guess"] = ag; dirty = True
            if dirty:
                _save_naming()

            default_artist = (data.get("artist") or "").strip()
            default_album = (data.get("album") or "").strip()
            save_cover = NAMING["save_cover"]

            created = []
            for it in items:
                bv = it.get("bvid")
                if not bv:
                    continue
                item = dict(it)
                item.setdefault("artist", default_artist or it.get("artist") or "")
                item.setdefault("album", default_album or it.get("album") or "")
                item["save_cover"] = save_cover
                t = _new_task(item, fmt)
                POOL.submit(_run_task, t["id"])
                created.append(t["id"])
            return self._json({"ok": True, "ids": created, "out_dir": OUT_DIR,
                               "naming": NAMING})

        if u.path == "/api/retag":
            res = apply_retag(
                data.get("id") or "",
                artist=data.get("artist") or "",
                title=data.get("title") or "",
                album=data.get("album") or "",
                cover_url=data.get("cover_url") or "",
            )
            return self._json(res, 200 if res.get("ok") else 400)

        if u.path == "/api/autorename":
            ids = data.get("ids") or []
            do_apply = bool(data.get("apply", False))
            with TASKS_LOCK:
                if not ids:
                    ids = [k for k, v in TASKS.items()
                           if v.get("stage") == "done" and v.get("path")]
                snaps = {k: dict(TASKS.get(k) or {}) for k in ids}

            out = []
            for tid in ids:
                t = snaps.get(tid) or {}
                if not t.get("path") or not os.path.exists(t["path"]):
                    continue
                try:
                    dur = int(round(probe_duration(t["path"]) or 0))
                    cands = meta_lookup(
                        t.get("vid_title") or t.get("title") or "", "", dur, limit=5,
                        up_name=t.get("author") or "")
                except Exception:                          # noqa: BLE001
                    cands = []

                if not cands:
                    out.append({"id": tid, "ok": False, "error": "没查到"})
                    continue

                best = cands[0]
                # 歌名太短（如「晴」「雨」）时要求更高分，避免张冠李戴
                from bmusic.metadata import _norm as _mn
                need = 100 if len(_mn(best.get("title", ""))) >= 3 else 150
                if best.get("score", 0) < need:
                    out.append({"id": tid, "ok": False,
                                "error": f"匹配度低（{best.get('score')}），跳过",
                                "cand": best})
                    continue

                row = {"id": tid, "ok": True, "cand": best,
                       "old": t.get("file_name") or ""}
                if do_apply:
                    r = apply_retag(tid, artist=best.get("artist") or "",
                                    title=best.get("title") or "",
                                    album=best.get("album") or "",
                                    cover_url=best.get("cover") or "")
                    row["ok"] = bool(r.get("ok"))
                    if r.get("ok"):
                        row["new"] = r["task"].get("file_name")
                    else:
                        row["error"] = r.get("error")
                out.append(row)

            # 可选：把输出目录里不属于任何任务的老文件也整理一遍
            if data.get("scan"):
                known = set()
                with TASKS_LOCK:
                    for v in TASKS.values():
                        if v.get("path"):
                            known.add(os.path.abspath(v["path"]))
                for root, _dirs, files in os.walk(OUT_DIR):
                    for fn in files:
                        if not fn.lower().endswith(EXTS):
                            continue
                        fp = os.path.abspath(os.path.join(root, fn))
                        if fp in known:
                            continue
                        try:
                            dur = int(round(probe_duration(fp) or 0))
                            cands = meta_lookup(fn, "", dur, limit=5)
                        except Exception:                  # noqa: BLE001
                            continue
                        if not cands:
                            continue
                        best = cands[0]
                        from bmusic.metadata import _norm as _mn
                        need = 100 if len(_mn(best.get("title", ""))) >= 3 else 150
                        if best.get("score", 0) < need:
                            continue
                        row = {"id": "", "ok": True, "cand": best,
                               "old": fn, "path": fp, "scanned": True}
                        if do_apply:
                            r = apply_retag(
                                path=fp,
                                artist=best.get("artist") or "",
                                title=best.get("title") or "",
                                album=best.get("album") or "",
                                cover_url=best.get("cover") or "")
                            row["ok"] = bool(r.get("ok"))
                            if r.get("ok"):
                                row["new"] = r["task"].get("file_name")
                            else:
                                row["error"] = r.get("error")
                        out.append(row)

            return self._json({"ok": True, "applied": do_apply,
                               "total": len(out), "items": out})

        if u.path == "/api/reveal":
            tid = data.get("id")
            with TASKS_LOCK:
                t = TASKS.get(tid)
            if t and t.get("path") and os.path.exists(t["path"]):
                # 容器里没有桌面环境，调起文件管理器会失败，这时候只把路径告诉前端
                ok = _open_in_file_manager(t["path"], select=True)
                return self._json({"ok": ok, "path": t["path"],
                                   "hint": "" if ok else "这是无桌面环境（如 Docker），"
                                                          "请按路径去容器挂载目录里找"})
            return self._json({"error": "文件不存在"}, 404)

        if u.path == "/api/open-dir":
            os.makedirs(OUT_DIR, exist_ok=True)
            ok = _open_in_file_manager(OUT_DIR)
            return self._json({"ok": ok, "path": OUT_DIR,
                               "hint": "" if ok else "这是无桌面环境（如 Docker），"
                                                      "请直接进挂载目录查看"})

        if u.path == "/api/clear":
            with TASKS_LOCK:
                for tid in [k for k, v in TASKS.items()
                            if v["stage"] in ("done", "error")]:
                    TASKS.pop(tid, None)
            return self._json({"ok": True})

        self.send_error(404)


def _q(s: str) -> str:
    from urllib.parse import quote
    return quote(s, safe="")


def main():
    os.makedirs(OUT_DIR, exist_ok=True)
    srv = ThreadingHTTPServer((HOST, PORT), Handler)
    url = f"http://{HOST}:{PORT}"
    print(f"bmusic 网页界面: {url}")
    print(f"保存目录: {OUT_DIR}")
    print("Ctrl+C 退出")
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        print("\n已停止。")
    finally:
        srv.server_close()


if __name__ == "__main__":
    main()
