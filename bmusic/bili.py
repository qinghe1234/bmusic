#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""B 站音乐搜索 / 音轨下载核心库。

设计要点
--------
* 零第三方依赖：只用标准库 urllib / hashlib / http.cookiejar。
* 搜索走 WBI 签名接口 ``/x/web-interface/wbi/search/type``；
  签名密钥从 ``/x/web-interface/nav`` 的 img_url / sub_url 派生。
* 音轨走 DASH：``/x/player/wbi/playurl`` 拿 ``dash.audio[]``，
  选码率最高的一路 m4s（裸 AAC，或 FLAC / 杜比），交给 ffmpeg 转码。
* 所有媒体请求都必须带 ``Referer: https://www.bilibili.com/`` 和桌面 UA，
  否则 CDN 直接 403。
"""

from __future__ import annotations

import hashlib
import http.cookiejar
import json
import os
import re
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

UA = (
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
)
REFERER = "https://www.bilibili.com/"
API = "https://api.bilibili.com"

# 本地配置文件（存 sessdata 等），环境变量优先级更高
_PKG_CONFIG = os.path.join(os.path.dirname(os.path.abspath(__file__)), "config.json")
_USER_CONFIG = os.path.expanduser("~/.config/bmusic/config.json")


def config_path() -> str:
    """配置文件该写到哪。

    优先级：BMUSIC_CONFIG 环境变量 > 包目录里已存在的 config.json（本地开发）
    > ~/.config/bmusic/config.json（容器 / 只读安装，配合挂载卷持久化）。
    """
    env = os.environ.get("BMUSIC_CONFIG")
    if env:
        return os.path.expanduser(env)
    if os.path.exists(_PKG_CONFIG) and os.access(_PKG_CONFIG, os.W_OK):
        return _PKG_CONFIG
    return _USER_CONFIG


# 读的时候三个位置都试，兼容老布局
CONFIG_PATHS = (config_path(), _PKG_CONFIG, _USER_CONFIG)


def load_config() -> dict:
    """读 bmusic 本地配置。找不到 / 解析失败都返回空 dict，不抛异常。"""
    seen = set()
    for path in CONFIG_PATHS:
        if path in seen:
            continue
        seen.add(path)
        try:
            with open(path, encoding="utf-8") as f:
                data = json.load(f)
            if isinstance(data, dict):
                return data
        except (OSError, ValueError):
            continue
    return {}


def save_config(data: dict) -> str:
    """原子写配置，权限 0600（里面有 sessdata）。返回写入路径。"""
    path = config_path()
    parent = os.path.dirname(path)
    if parent:
        os.makedirs(parent, exist_ok=True)
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False, indent=2)
    os.replace(tmp, path)
    try:
        os.chmod(path, 0o600)
    except OSError:
        pass
    return path


def update_config(**kw) -> dict:
    """合并几个键进配置并落盘。"""
    data = load_config()
    data.update(kw)
    save_config(data)
    return data


def configured_sessdata() -> str | None:
    """sessdata 取值顺序：环境变量 BILI_SESSDATA > 配置文件 sessdata。"""
    return os.environ.get("BILI_SESSDATA") or load_config().get("sessdata") or None

# WBI 混淆表（官方前端硬编码的 64 位重排表）
MIXIN_KEY_ENC_TAB = [
    46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35,
    27, 43, 5, 49, 33, 9, 42, 19, 29, 28, 14, 39, 12, 38, 41, 13,
    37, 48, 7, 16, 24, 55, 40, 61, 26, 17, 0, 1, 60, 51, 30, 4,
    22, 25, 54, 21, 56, 59, 6, 63, 57, 62, 11, 36, 20, 34, 44, 52,
]

# DASH 音频清晰度 id -> 说明
AUDIO_QUALITY = {
    30216: "64K",
    30232: "132K",
    30280: "192K",
    30250: "杜比全景声",
    30251: "Hi-Res 无损",
}


class BiliError(Exception):
    """业务/网络错误。"""


def _strip_html(text: str) -> str:
    import html as _html
    return _html.unescape(re.sub(r"<[^>]+>", "", text or "")).strip()


def _fix_pic(url: str) -> str:
    if not url:
        return ""
    if url.startswith("//"):
        return "https:" + url
    return url


def _human_duration(sec) -> str:
    """接受秒数、'3:45'、'1:02:03' 三种形式，统一成 m:ss / h:mm:ss。"""
    if isinstance(sec, str):
        sec = sec.strip()
        if ":" in sec:
            parts = [x for x in sec.split(":") if x.isdigit()]
            if not parts:
                return "?"
            total = 0
            for x in parts:
                total = total * 60 + int(x)
            sec = total
        else:
            try:
                sec = int(float(sec))
            except ValueError:
                return "?"
    try:
        sec = int(sec)
    except (TypeError, ValueError):
        return "?"
    if sec >= 3600:
        return f"{sec // 3600}:{(sec % 3600) // 60:02d}:{sec % 60:02d}"
    return f"{sec // 60}:{sec % 60:02d}"


class BiliClient:
    """一个带 cookie 会话的 B 站客户端，线程安全（cookie 写入加锁）。"""

    def __init__(self, sessdata: str | None = None, cookies: dict | None = None,
                 timeout: int = 20):
        self.timeout = timeout
        self._lock = threading.RLock()
        self._jar = http.cookiejar.CookieJar()
        self._opener = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(self._jar)
        )
        self._wbi: str | None = None
        self._wbi_ts = 0.0

        if sessdata:
            self.set_cookie("SESSDATA", sessdata)
        for k, v in (cookies or {}).items():
            if v:
                self.set_cookie(k, v)
        self._bootstrap()

    # ------------------------------------------------------------------ cookie
    def set_cookie(self, name: str, value: str) -> None:
        if not value:
            return
        c = http.cookiejar.Cookie(
            version=0, name=name, value=value, port=None, port_specified=False,
            domain=".bilibili.com", domain_specified=True, domain_initial_dot=True,
            path="/", path_specified=True, secure=False, expires=None,
            discard=True, comment=None, comment_url=None, rest={}, rfc2109=False,
        )
        with self._lock:
            self._jar.set_cookie(c)

    def cookie_header(self) -> str:
        with self._lock:
            return "; ".join(f"{c.name}={c.value}" for c in self._jar)

    def _bootstrap(self) -> None:
        """拿 buvid3 / buvid4，缺了搜索接口容易 -412。"""
        try:
            d = self._request(f"{API}/x/frontend/finger/spi", auth=False)
            data = d.get("data") or {}
            if data.get("b_3"):
                self.set_cookie("buvid3", data["b_3"])
            if data.get("b_4"):
                self.set_cookie("buvid4", data["b_4"])
        except BiliError:
            pass

    # ----------------------------------------------------------------- request
    def _request(self, url: str, params: dict | None = None, headers: dict | None = None,
                 data: bytes | None = None, raw: bool = False, auth: bool = True):
        if params:
            url = url + ("&" if "?" in url else "?") + urllib.parse.urlencode(params)
        h = {
            "User-Agent": UA,
            "Referer": REFERER,
            "Origin": "https://www.bilibili.com",
            "Accept": "application/json, text/plain, */*",
            "Accept-Language": "zh-CN,zh;q=0.9",
        }
        if auth:
            ck = self.cookie_header()
            if ck:
                h["Cookie"] = ck
        if headers:
            h.update(headers)
        req = urllib.request.Request(url, headers=h, data=data)
        try:
            with self._opener.open(req, timeout=self.timeout) as r:
                body = r.read()
        except urllib.error.HTTPError as e:
            raise BiliError(f"HTTP {e.code}: {url.split('?')[0]}") from e
        except urllib.error.URLError as e:
            raise BiliError(f"网络错误: {e.reason}") from e
        if raw:
            return body
        try:
            return json.loads(body.decode("utf-8"))
        except Exception as e:
            raise BiliError("接口返回非 JSON（可能被风控）: " + body[:160].decode("utf-8", "replace")) from e

    # --------------------------------------------------------------------- WBI
    def _wbi_key(self) -> str:
        with self._lock:
            if self._wbi and time.time() - self._wbi_ts < 3600:
                return self._wbi
        d = self._request(f"{API}/x/web-interface/nav")
        wbi = (d.get("data") or {}).get("wbi_img") or {}
        img = os.path.splitext(wbi.get("img_url", "").rsplit("/", 1)[-1])[0]
        sub = os.path.splitext(wbi.get("sub_url", "").rsplit("/", 1)[-1])[0]
        if not img or not sub:
            raise BiliError("无法获取 WBI 密钥（nav 接口异常）")
        raw = img + sub
        mixin = "".join(raw[i] for i in MIXIN_KEY_ENC_TAB if i < len(raw))[:32]
        with self._lock:
            self._wbi, self._wbi_ts = mixin, time.time()
        return mixin

    def _sign(self, params: dict) -> dict:
        mixin = self._wbi_key()
        p = {k: v for k, v in params.items() if v is not None}
        p["wts"] = int(time.time())
        # 值里剔除 !'()* 再排序编码，这是 WBI 规范
        cleaned = sorted(
            (k, re.sub(r"[!'()*]", "", str(v))) for k, v in p.items()
        )
        query = urllib.parse.urlencode(cleaned)
        p["w_rid"] = hashlib.md5((query + mixin).encode("utf-8")).hexdigest()
        return p

    # ------------------------------------------------------------------ search
    def search(self, keyword: str, page: int = 1, page_size: int = 20,
               order: str = "") -> dict:
        """搜视频。order: '' | 'totalrank' | 'click' | 'pubdate' | 'dm' | 'stow'"""
        params = {
            "search_type": "video",
            "keyword": keyword,
            "page": page,
            "page_size": page_size,
        }
        if order:
            params["order"] = order
        d = self._request(f"{API}/x/web-interface/wbi/search/type", self._sign(params))
        if d.get("code") != 0:
            raise BiliError(f"搜索失败 code={d.get('code')} {d.get('message')}")
        payload = d.get("data") or {}
        items = []
        for it in payload.get("result") or []:
            if it.get("type") and it["type"] != "video":
                continue
            items.append({
                "bvid": it.get("bvid") or "",
                "aid": it.get("aid"),
                "title": _strip_html(it.get("title")),
                "author": it.get("author") or "",
                "mid": it.get("mid"),
                "pic": _fix_pic(it.get("pic") or ""),
                "duration": _human_duration(it.get("duration")),
                "duration_sec": _dur_sec(it.get("duration")),
                "play": it.get("play") or 0,
                "pubdate": it.get("pubdate") or 0,
                "desc": _strip_html(it.get("description"))[:200],
            })
        return {"total": payload.get("numResults") or 0, "items": items}

    # -------------------------------------------------------------- video info
    def video(self, bvid: str) -> dict:
        d = self._request(f"{API}/x/web-interface/view", {"bvid": bvid})
        if d.get("code") != 0:
            raise BiliError(f"取视频信息失败 code={d.get('code')} {d.get('message')}")
        v = d["data"]
        pages = v.get("pages") or []
        return {
            "bvid": v.get("bvid"),
            "aid": v.get("aid"),
            "title": v.get("title") or "",
            "author": (v.get("owner") or {}).get("name") or "",
            "mid": (v.get("owner") or {}).get("mid"),
            "pic": _fix_pic(v.get("pic") or ""),
            "desc": (v.get("desc") or "")[:400],
            "duration": _human_duration(v.get("duration")),
            "duration_sec": v.get("duration") or 0,
            "pubdate": v.get("pubdate") or 0,
            "cid": v.get("cid"),
            "pages": [
                {"cid": p.get("cid"), "page": p.get("page"), "part": p.get("part"),
                 "duration": _human_duration(p.get("duration"))}
                for p in pages
            ],
        }

    # ------------------------------------------------------------- audio stream
    def audio_streams(self, bvid: str, cid: int) -> list[dict]:
        """返回按码率降序排列的音轨列表。"""
        params = {"bvid": bvid, "cid": cid, "fnval": 4048, "fnver": 0, "fourk": 1}
        d = None
        last = None
        for path in ("/x/player/wbi/playurl", "/x/player/playurl"):
            try:
                p = self._sign(params) if "wbi" in path else params
                d = self._request(f"{API}{path}", p)
                if d.get("code") == 0:
                    break
                last = d
            except BiliError as e:
                last = e
                d = None
        if not d or d.get("code") != 0:
            msg = last.get("message") if isinstance(last, dict) else last
            raise BiliError(f"取播放地址失败: {msg}")

        data = d.get("data") or {}
        dash = data.get("dash") or {}
        streams: list[dict] = []

        for a in dash.get("audio") or []:
            base = a.get("baseUrl") or a.get("base_url")
            if not base:
                continue
            qid = a.get("id")
            streams.append({
                "url": base,
                "backup": [u for u in (a.get("backupUrl") or []) if u],
                "id": qid,
                "quality": AUDIO_QUALITY.get(qid, str(qid)),
                "bandwidth": a.get("bandwidth") or 0,
                "codecs": a.get("codecs") or "",
                "mime": a.get("mimeType") or "audio/mp4",
                "flac": False,
            })

        # 杜比 / Hi-Res 单独挂在 dash.flac / dash.dolby
        flac = dash.get("flac") or {}
        if flac.get("audio"):
            base = flac["audio"].get("baseUrl") or flac["audio"].get("base_url")
            if base:
                streams.append({
                    "url": base, "backup": [], "id": flac["audio"].get("id", 30251),
                    "quality": "Hi-Res 无损", "bandwidth": 9999999,
                    "codecs": "flac", "mime": "audio/flac", "flac": True,
                })

        streams.sort(key=lambda s: s["bandwidth"], reverse=True)
        if not streams:
            raise BiliError("该视频没有可用的纯音频轨（可能是直播/付费）")
        return streams

    # ----------------------------------------------------------------- download
    def download(self, url: str, dest: str, progress=None, cancel=None,
                 backup: list[str] | None = None) -> str:
        """流式下载 m4s/flac 到 dest，progress(已下载, 总字节)。"""
        urls = [url] + list(backup or [])
        last_err = None
        for u in urls:
            try:
                req = urllib.request.Request(u, headers={
                    "User-Agent": UA, "Referer": REFERER,
                    "Origin": "https://www.bilibili.com",
                    "Accept": "*/*",
                })
                with self._opener.open(req, timeout=self.timeout) as r, open(dest, "wb") as f:
                    total = int(r.headers.get("Content-Length") or 0)
                    got = 0
                    while True:
                        if cancel and cancel():
                            raise BiliError("已取消")
                        chunk = r.read(262144)
                        if not chunk:
                            break
                        f.write(chunk)
                        got += len(chunk)
                        if progress:
                            progress(got, total)
                if os.path.getsize(dest) < 1024:
                    raise BiliError("下载内容过小，可能被 CDN 拒绝")
                return dest
            except Exception as e:  # 换备用域名重试
                last_err = e
                continue
        raise BiliError(f"音轨下载失败: {last_err}")

    def fetch_bytes(self, url: str) -> bytes:
        req = urllib.request.Request(url, headers={
            "User-Agent": UA, "Referer": REFERER, "Accept": "*/*",
        })
        with self._opener.open(req, timeout=self.timeout) as r:
            return r.read()


def _dur_sec(v) -> int:
    """'3:45' / 225 / '1:02:03' -> 秒"""
    if isinstance(v, (int, float)):
        return int(v)
    if not v:
        return 0
    parts = str(v).split(":")
    try:
        parts = [int(p) for p in parts]
    except ValueError:
        return 0
    sec = 0
    for p in parts:
        sec = sec * 60 + p
    return sec


_RE_BV = re.compile(r"(BV[0-9A-Za-z]{10})")
_RE_PAGE = re.compile(r"[?&]p=(\d+)(?:&|#|$)")
_RE_URL = re.compile(r"https?://[^\s\u4e00-\u9fff\"\'<>\uff08\uff09\u3010\u3011]+")


def parse_bvid(text: str) -> str | None:
    """从 URL / 纯 bvid / 'BV1xx411c7mD' 中提取 bvid。"""
    m = _RE_BV.search(text or "")
    return m.group(1) if m else None


def parse_page(text: str) -> int | None:
    """从 URL 里提取分 P（?p=3 / &p=3）。"""
    m = _RE_PAGE.search(text or "")
    return int(m.group(1)) if m else None


def extract_url(text: str) -> str | None:
    """从整段分享文案里抠出第一条 http(s) 链接。

    兼容 App 分享的「【标题】 https://b23.tv/xxxx」这种带文字的格式。
    """
    if not text:
        return None
    text = text.strip()
    if text.startswith(("http://", "https://")):
        return text.split()[0]
    m = _RE_URL.search(text)
    return m.group(0) if m else None


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def resolve_short_link(url: str, timeout: int = 10) -> str:
    """跟随 b23.tv 之类的短链，返回跳转后的真实 URL。

    不自动跟随（redirect_request 返回 None），直接读 302 的 Location，
    省一次下载。拿不到 Location 时退化为最终 URL。
    """
    url = extract_url(url) or url
    req = urllib.request.Request(url, headers={
        "User-Agent": UA,
        "Referer": "https://www.bilibili.com/",
    })
    opener = urllib.request.build_opener(_NoRedirect)
    try:
        with opener.open(req, timeout=timeout) as r:
            loc = r.headers.get("Location") or r.geturl()
    except urllib.error.HTTPError as e:
        loc = (e.headers.get("Location") if e.headers else "") or ""
    except Exception as e:
        raise BiliError(f"短链接解析失败: {e}") from e
    if not loc:
        return url
    # Location 可能是相对路径（/video/BVxx/），补成绝对 URL
    return urllib.parse.urljoin(url, loc)
