"""联网查歌曲的真实元信息（歌名 / 歌手 / 专辑 / 封面 / 时长）。

主源用 QQ 音乐：中文曲库最全、有专辑名和封面、返回的时长能跟 B 站
视频时长精确对上（用来打分挑出正确版本）。iTunes 和网易云做兜底，
前者英文歌全，后者偶尔能补到 QQ 缺的小众曲目。

全部走标准库 urllib，不需要任何第三方依赖或 API key。
"""

from __future__ import annotations

import difflib
import json
import os
import re
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor

UA = ("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 "
      "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
TIMEOUT = 12

QQ_COVER = "https://y.gtimg.cn/music/photo_new/T002R500x500M000{}.jpg"
ITUNES_COVER_SIZE = "1200x1200bb"


_THROTTLE_LOCK = threading.Lock()
_LAST_CALL = [0.0]


def _throttle(min_gap: float = 0.12) -> None:
    """所有元信息请求串行化并留最小间隔，避免并发任务把对方接口打到限流。"""
    with _THROTTLE_LOCK:
        gap = time.time() - _LAST_CALL[0]
        if gap < min_gap:
            time.sleep(min_gap - gap)
        _LAST_CALL[0] = time.time()


def _get(url: str, headers: dict | None = None, timeout: int = TIMEOUT) -> bytes:
    h = {"User-Agent": UA, "Accept": "application/json, */*"}
    if headers:
        h.update(headers)
    _throttle()
    req = urllib.request.Request(url, headers=h)
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.read()


# ------------------------------------------------------------------ QQ 音乐
def search_qq(keyword: str, limit: int = 10) -> list[dict]:
    url = ("https://c.y.qq.com/soso/fcgi-bin/client_search_cp?w="
           + urllib.parse.quote(keyword)
           + f"&format=json&n={limit}&p=1&cr=1&new_json=1&t=0")
    try:
        raw = _get(url, {"Referer": "https://y.qq.com/"})
        d = json.loads(raw.decode("utf-8", "replace"))
    except (urllib.error.URLError, OSError, ValueError):
        return []

    out: list[dict] = []
    for s in (((d.get("data") or {}).get("song") or {}).get("list") or []):
        album = s.get("album") or {}
        mid = album.get("mid") or ""
        # 用户库里的多人写法是「张信哲、黄霄雲」，这里统一转
        singers = [x.get("name") for x in (s.get("singer") or []) if x.get("name")]
        name = (s.get("name") or "").strip()
        if not name:
            continue
        out.append({
            "source": "qq",
            "title": name,
            "artist": "、".join(singers),
            "album": (album.get("name") or "").strip(),
            "duration": int(s.get("interval") or 0),
            "cover": QQ_COVER.format(mid) if mid else "",
        })
    return out


# ------------------------------------------------------------------- 网易云
def search_netease(keyword: str, limit: int = 10) -> list[dict]:
    url = ("https://music.163.com/api/search/get/web?s="
           + urllib.parse.quote(keyword) + f"&type=1&limit={limit}&offset=0")
    try:
        raw = _get(url, {"Referer": "https://music.163.com/"})
        d = json.loads(raw.decode("utf-8", "replace"))
    except (urllib.error.URLError, OSError, ValueError):
        return []

    out: list[dict] = []
    for s in ((d.get("result") or {}).get("songs") or []):
        al = s.get("album") or {}
        name = (s.get("name") or "").strip()
        if not name:
            continue
        out.append({
            "source": "netease",
            "title": name,
            "artist": "、".join(a.get("name", "") for a in (s.get("artists") or [])),
            "album": (al.get("name") or "").strip(),
            "duration": int(round((s.get("duration") or 0) / 1000)),
            "cover": al.get("picUrl") or "",
        })
    return out


# -------------------------------------------------------------------- iTunes
def search_itunes(keyword: str, limit: int = 10) -> list[dict]:
    url = ("https://itunes.apple.com/search?term="
           + urllib.parse.quote(keyword)
           + f"&media=music&entity=song&limit={limit}")
    try:
        raw = _get(url)
        d = json.loads(raw.decode("utf-8", "replace"))
    except (urllib.error.URLError, OSError, ValueError):
        return []

    out: list[dict] = []
    for s in d.get("results") or []:
        name = (s.get("trackName") or "").strip()
        if not name:
            continue
        cover = s.get("artworkUrl100") or ""
        # Apple 的图是 100x100 缩略图，换尺寸参数就能拿大图
        if cover:
            cover = re.sub(r"/\d+x\d+[a-z]*\.(jpg|png)$",
                           f"/{ITUNES_COVER_SIZE}.jpg", cover)
        out.append({
            "source": "itunes",
            "title": name,
            "artist": (s.get("artistName") or "").replace(" & ", "、"),
            "album": (s.get("collectionName") or "").strip(),
            "duration": int(round((s.get("trackTimeMillis") or 0) / 1000)),
            "cover": cover,
        })
    return out


# ---------------------------------------------------------------- 打分与合并
_PAREN = re.compile(r"[（(\[【][^）)\]】]{0,40}[）)\]】]")
_NOISE = re.compile(r"[\s\-_·・.,:;!?'\"“”‘’、/&\\|]+")


def _norm(s: str) -> str:
    """归一化：去掉括号里的版本标记、标点、空格，全小写。"""
    t = _PAREN.sub("", s or "")
    return _NOISE.sub("", t).lower().strip()


def score_item(item: dict, title: str, artist: str = "", duration: int = 0,
               up_name: str = "", context: str = "") -> float:
    """给候选打分：歌名 > 歌手 > 时长，时长对得上是最强的信号。

    up_name 是 B 站 UP 主名，只用来「软加分」——很多音乐区 UP 主就是歌手本人
    （比如黄霄雲官方号），名字对得上说明大概率是原唱而不是翻唱。不拿它当搜索词，
    因为大部分 UP 主只是搬运工，名字会污染查询。
    """
    sc = 0.0
    # 歌名比对前先剥掉方括号/圆括号里的版本水印（「斗牛【1st JAY】」→「斗牛」），
    # 否则永远只能算部分匹配，分数被翻唱压过来
    _bare = re.sub(r"[【\[（(][^】\]）)]*[】\]）)]", "", title or "").strip()
    nt = _norm(_bare) if len(_norm(_bare)) >= 2 else _norm(title)
    it = _norm(item.get("title", ""))
    if nt and it:
        if nt == it:
            sc += 130
        elif nt in it or it in nt:
            sc += 55
        else:
            sc += difflib.SequenceMatcher(None, nt, it).ratio() * 45

    na = _norm(artist)
    if na:
        parts = [p for p in re.split(r"[、/&,]", item.get("artist", "")) if p.strip()]
        np_ = [_norm(p) for p in parts]
        if na in np_:
            sc += 70
        elif any(na in p or p in na for p in np_ if p):
            sc += 45

    if duration and item.get("duration"):
        diff = abs(duration - item["duration"])
        if diff <= 2:
            sc += 90
        elif diff <= 5:
            sc += 55
        elif diff <= 12:
            sc += 20
        elif diff > 60:
            # 视频常常是剪辑版/片段，时长天然对不上，只轻轻扣一点
            sc -= 15

    parts = [p for p in re.split(r"[、/&,]", item.get("artist", "")) if p.strip()]
    names = [_norm(p) for p in parts]

    nu = _norm(up_name)
    if nu and not na and names:
        if nu in names:
            sc += 50          # UP 主就是这首歌的歌手 → 原唱，而不是翻唱
        elif any(nu in p or p in nu for p in names if p):
            sc += 25

    # 视频总标题/合集名里出现候选歌手名 → 强提示。常见于「周杰伦全MV 200P」
    # 这种合集，分 P 标题只有歌名，靠合集名才能认出是谁的歌。
    nc = _norm(context)
    if nc and not na and names:
        for n in names:
            if n and len(n) >= 2 and n in nc:
                sc += 40
                break

    if item.get("cover"):
        sc += 5
    if item.get("album"):
        sc += 3
    return sc


def mark_album_title(items: list[dict]) -> list[dict]:
    """标出「专辑同名曲」—— 歌名和专辑名一样的那些，最容易跟专辑里别的歌搞混。"""
    for it in items:
        t, a = _norm(it.get("title", "")), _norm(it.get("album", ""))
        it["same_as_album"] = bool(t) and t == a
    return items


def _dedup(items: list[dict]) -> list[dict]:
    seen: dict[str, dict] = {}
    for it in items:
        key = _norm(it.get("title", "")) + "#" + _norm(it.get("artist", ""))
        if not key.strip("#"):
            continue
        old = seen.get(key)
        # 同一首歌多个来源时，优先留带封面的、时长更长的（正片而非片段）
        if old is None:
            seen[key] = it
        else:
            better = (bool(it.get("cover")) and not old.get("cover")) or \
                     (it.get("duration", 0) > old.get("duration", 0) + 30 and
                      it.get("source") == "qq")
            if better:
                seen[key] = it
    return list(seen.values())


def lookup(title: str, artist: str = "", duration: int = 0, limit: int = 12,
           sources: tuple[str, ...] = ("qq", "itunes", "netease"),
           up_name: str = "", context: str = "") -> list[dict]:
    """多源搜索 + 打分排序，返回最可能的歌曲信息候选。

    title 可以很脏（B 站标题原文），内部会先洗干净再搜。
    duration 是 B 站视频的秒数，用来锁定正确版本。
    """
    from .naming import guess_artist, guess_title

    clean_t = guess_title(title) or (title or "").strip()
    clean_a = artist or guess_artist(title)

    # 查询词由宽到窄各搜一轮，命中率高而且不浪费请求
    queries: list[str] = []
    if clean_t and clean_a:
        queries.append(f"{clean_t} {clean_a}")
    if clean_t:
        queries.append(clean_t)
    # 再来一轮「剥掉方括号内容」的：合集分 P 常写成「斗牛【1st JAY】」，
    # 方括号里是版本水印不是歌名，不剥掉就搜不到
    bare = re.sub(r"[【\[（(][^】\]）)]*[】\]）)]", "", clean_t).strip()
    if bare and bare != clean_t and len(bare) >= 2:
        queries.append(bare)
    if not queries:
        return []

    funcs = {"qq": search_qq, "itunes": search_itunes, "netease": search_netease}
    active = [funcs[s] for s in sources if s in funcs]

    jobs = [(fn, q) for q in queries[:3] for fn in active]
    results: list[dict] = []
    with ThreadPoolExecutor(max_workers=min(6, len(jobs) or 1)) as pool:
        for part in pool.map(lambda j: j[0](j[1], limit=8), jobs):
            results.extend(part)

    if not results:
        return []

    for it in results:
        it["score"] = round(
            score_item(it, clean_t, clean_a, duration, up_name, context), 1)
        it["clean_title"] = clean_t
        it["clean_artist"] = clean_a

    results = _dedup(results)
    mark_album_title(results)
    # 排序：分数优先；同分时「专辑名和歌名不一样」的排前面（正片收在专辑里，
    # 翻唱/翻版多半是单曲或同名合辑），再按来源可信度 qq > netease > itunes
    _rank = {"qq": 0, "netease": 1, "itunes": 2}
    results.sort(key=lambda x: (-x["score"],
                                bool(x.get("same_as_album")),
                                _rank.get(x.get("source", ""), 9)))
    return results[:limit]


def cover_bytes(url: str, timeout: int = TIMEOUT) -> bytes | None:
    """下载封面图片，失败返回 None。"""
    if not url:
        return None
    try:
        data = _get(url, {"Referer": "https://y.qq.com/"}, timeout=timeout)
    except (urllib.error.URLError, OSError):
        return None
    return data if len(data) >= 512 else None
