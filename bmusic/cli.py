#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""命令行入口。

    python3 bmusic/cli.py search "晴天 周杰伦"
    python3 bmusic/cli.py get "晴天 周杰伦" -n 3 -f mp3 -o ~/Music
    python3 bmusic/cli.py dl BV1BZbSzZEGT -o ~/Music
    python3 bmusic/cli.py ui           # 起网页界面
"""

from __future__ import annotations

import argparse
import os
import sys

_HERE = os.path.dirname(os.path.abspath(__file__))
_ROOT = os.path.dirname(_HERE)
# 同时支持 `python3 bmusic/cli.py` 和 `python3 -m bmusic.cli`
if _ROOT not in sys.path:
    sys.path.insert(0, _ROOT)

from bmusic.bili import (                                    # noqa: E402
    BiliClient, BiliError, configured_sessdata, parse_bvid, parse_page,
)
from bmusic.downloader import download_song                  # noqa: E402
from bmusic.convert import SUPPORTED_FORMATS                 # noqa: E402


C = {
    "dim": "\033[2m", "bold": "\033[1m", "cyan": "\033[36m",
    "green": "\033[32m", "yellow": "\033[33m", "red": "\033[31m",
    "mag": "\033[35m", "off": "\033[0m",
}


def _c(key, text):
    if not sys.stdout.isatty():
        return text
    return f"{C.get(key, '')}{text}{C['off']}"


def _size(n):
    for unit in ("B", "KB", "MB", "GB"):
        if n < 1024 or unit == "GB":
            return f"{n:.1f}{unit}"
        n /= 1024
    return f"{n:.1f}GB"


def _play(n):
    try:
        n = int(n)
    except Exception:
        return "-"
    if n >= 10000:
        return f"{n/10000:.1f}万"
    return str(n)


def make_client(args) -> BiliClient:
    sess = getattr(args, "sessdata", None) or configured_sessdata()
    return BiliClient(sessdata=sess)


def cmd_search(args):
    c = make_client(args)
    r = c.search(args.keyword, page=args.page, page_size=args.number, order=args.order or "")
    print(_c("dim", f"关键词 “{args.keyword}”  共约 {r['total']} 个结果，第 {args.page} 页\n"))
    for i, it in enumerate(r["items"], 1):
        print(f"{_c('cyan', f'[{i:>2}]')} {_c('bold', it['title'][:70])}")
        print(f"      {_c('dim', 'UP:')} {it['author']:<16} "
              f"{_c('dim', '时长:')} {it['duration']:>6}  "
              f"{_c('dim', '播放:')} {_play(it['play'])}  "
              f"{_c('mag', it['bvid'])}")
    if not r["items"]:
        print(_c("yellow", "没有搜到结果，换个关键词试试。"))


def _progress_printer(state):
    stage = state.get("stage")
    if stage == "download":
        pct = state.get("percent") or 0
        got, total = state.get("got", 0), state.get("total", 0)
        bar_len = 28
        filled = int(bar_len * pct / 100)
        bar = "█" * filled + "░" * (bar_len - filled)
        end = "\n" if pct >= 100 else ""
        sys.stdout.write(f"\r  {_c('cyan', bar)} {pct:5.1f}%  {_size(got)}/{_size(total) or '?'}{end}")
    elif stage == "convert":
        sys.stdout.write(f"\r  {_c('cyan', '转码中…')}{' ' * 40}\n")
    sys.stdout.flush()


def _do_download(c, bvid, args, index=None, part=None):
    label = f"[{index}] " if index else ""
    try:
        print(f"{_c('dim', label + '解析 ' + bvid)}")
        res = download_song(
            c, bvid,
            out_dir=os.path.expanduser(args.output),
            fmt=args.format,
            bitrate=args.bitrate,
            cover=not args.no_cover,
            progress=_progress_printer,
            part=part or getattr(args, "part", None),
            artist=getattr(args, "artist", None),
            title=getattr(args, "title", None),
            album=getattr(args, "album", None),
            tag_mode=getattr(args, "tag_mode", None),
            auto_guess=not getattr(args, "no_guess", False),
        )
        print(f"  {_c('green', '✓')} {_c('bold', os.path.basename(res['path']))}")
        detail = f"{res['quality']} / {res['codec']} / {_size(res['size'])}"
        print(f"    {_c('dim', detail)}")
        print(f"    {_c('dim', res['path'])}")
        return True
    except BiliError as e:
        print(f"  {_c('red', '✗')} {bvid}: {e}")
    except Exception as e:
        print(f"  {_c('red', '✗')} {bvid}: {type(e).__name__}: {e}")
    return False


def cmd_get(args):
    c = make_client(args)
    r = c.search(args.keyword, page_size=max(args.number, 10))
    items = r["items"]
    if not items:
        print(_c("yellow", "没有搜到结果。"))
        return 1

    picks = items[:args.number]
    print(_c("dim", f"关键词 “{args.keyword}”，准备下载前 {len(picks)} 个结果："))
    for i, it in enumerate(picks, 1):
        print(f"  {_c('cyan', str(i))}. {it['title'][:66]}  {_c('dim', it['duration'])}")

    if not args.yes:
        try:
            ans = input(_c("yellow", "继续？[Y/n] ")).strip().lower()
        except EOFError:
            ans = "y"
        if ans not in ("", "y", "yes"):
            print("已取消。")
            return 1

    ok = 0
    for i, it in enumerate(picks, 1):
        print()
        if _do_download(c, it["bvid"], args, i):
            ok += 1
    print(f"\n完成 {ok}/{len(picks)}，保存到 {os.path.expanduser(args.output)}")
    return 0 if ok else 1


def cmd_dl(args):
    c = make_client(args)
    targets = args.targets
    ok = 0
    for i, t in enumerate(targets, 1):
        bv = parse_bvid(t) or t
        if _do_download(c, bv, args, i if len(targets) > 1 else None,
                        part=getattr(args, "part", None),
                        artist=getattr(args, "artist", None),
                        title=getattr(args, "title", None),
                        album=getattr(args, "album", None),
                        tag_mode=getattr(args, "tag_mode", None),
                        auto_guess=not getattr(args, "no_guess", False)):
            ok += 1
    print(f"\n完成 {ok}/{len(targets)}")
    return 0 if ok else 1


def cmd_ui(_args):
    from bmusic import server
    server.main()


def build_parser():
    p = argparse.ArgumentParser(
        prog="bmusic",
        description="B 站音乐搜索 & 音轨下载（搜索视频 → 提纯音频 → mp3/flac/m4a）",
    )
    p.add_argument("--sessdata", help="B 站 SESSDATA cookie，缺省读环境变量 BILI_SESSDATA")
    sub = p.add_subparsers(dest="cmd", required=True)

    def add_out(sp):
        sp.add_argument("-o", "--output", default=".", help="保存目录（默认当前目录）")
        sp.add_argument("-f", "--format", default="mp3", choices=list(SUPPORTED_FORMATS),
                        help="输出格式（默认 mp3）")
        sp.add_argument("--bitrate", default="320k", help="有损编码码率（默认 320k）")
        sp.add_argument("--no-cover", action="store_true", help="不嵌入封面")
        sp.add_argument("--artist", default=None,
                        help="手动指定歌手（默认自动从标题识别）")
        sp.add_argument("--title", default=None, help="手动指定歌名")
        sp.add_argument("--album", default=None, help="手动指定专辑，默认用歌名")
        sp.add_argument("--tag-mode", default=None, choices=["auto", "sq", "hq", "off"],
                        help="文件名标记：auto 按源 / sq 一律 _SQ / hq 一律 _HQ / off 不加")
        sp.add_argument("--no-guess", action="store_true",
                        help="不自动识别歌名歌手，直接用 B 站原标题")
        sp.add_argument("-P", "--part", type=int, default=None,
                        help="只下指定分 P（合集视频用，如 -P 3）")

    s = sub.add_parser("search", help="只搜索，看结果")
    s.add_argument("keyword")
    s.add_argument("-p", "--page", type=int, default=1)
    s.add_argument("-n", "--number", type=int, default=10)
    s.add_argument("--order", default="", choices=["", "totalrank", "click", "pubdate", "dm", "stow"],
                   help="排序：综合/播放/最新/弹幕/收藏")
    s.set_defaults(func=cmd_search)

    g = sub.add_parser("get", help="搜索并下载前 N 个结果")
    g.add_argument("keyword")
    g.add_argument("-n", "--number", type=int, default=1, help="下载前几个（默认 1）")
    g.add_argument("-y", "--yes", action="store_true", help="跳过确认")
    add_out(g)
    g.set_defaults(func=cmd_get)

    d = sub.add_parser("dl", help="按 BV 号 / 链接直接下载")
    d.add_argument("targets", nargs="+", help="BV 号或视频链接，可多个")
    add_out(d)
    d.set_defaults(func=cmd_dl)

    u = sub.add_parser("ui", help="启动网页界面")
    u.set_defaults(func=cmd_ui)

    return p


def main(argv=None):
    args = build_parser().parse_args(argv)
    try:
        return args.func(args) or 0
    except BiliError as e:
        print(_c("red", f"错误: {e}"), file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        print("\n中断。")
        return 130


if __name__ == "__main__":
    sys.exit(main())
