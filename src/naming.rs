//! 文件名模板、音质标记与从视频标题里猜歌名 / 歌手，规则与 Python 版 naming.py 一致。

use regex::Regex;
use std::sync::LazyLock;

pub const DEFAULT_TEMPLATE: &str = "{artist} - {title}{tag}";
pub const LOSSLESS_BANDWIDTH: u64 = 800_000;

static BAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[\\/:*?"<>|\r\n\t]+"#).unwrap());
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
static MULTI_SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{2,}").unwrap());
static BRACKET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"《([^《》]{1,80})》").unwrap());
static NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[【\[（(][^】\]）)]{0,30}(无损|Hi-?Res|4K|8K|MV|官方|高清|完整版|音质|纯享|收藏|搬运|字幕|动态歌词|歌词|现场|Live版)[^】\]）)]{0,10}[】\]）)]",
    )
    .unwrap()
});
static DASH_SP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+[-–—|｜]+\s+").unwrap());
static DASH_ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*[-–—|｜]+\s*").unwrap());
static PROSE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"[…，。！？、；：\"“”‘’]|\d{2}:\d{2}|\d+万|播放|订阅|合集|更新"#).unwrap()
});

pub fn safe_filename(name: &str, maxlen: usize) -> String {
    let name = BAD.replace_all(name.trim(), "_");
    let name = SPACES.replace_all(&name, " ");
    let name = name.trim_matches(|c| c == ' ' || c == '.');
    let name = if name.is_empty() { "untitled" } else { name };
    let mut name: String = name.chars().take(maxlen).collect();
    name.truncate(name.floor_char_boundary(224));
    name
}

pub fn is_lossless_source(kind: &str, bandwidth: u64) -> bool {
    kind == "flac" || bandwidth >= LOSSLESS_BANDWIDTH
}

pub fn tag_enabled(tag_mode: &str) -> bool {
    tag_mode != "off"
}

pub fn resolve_lossless(tag_mode: &str, real_lossless: bool) -> bool {
    match tag_mode.to_ascii_lowercase().as_str() {
        "sq" => true,
        "hq" => false,
        _ => real_lossless,
    }
}

pub fn quality_tag(lossless: bool, enabled: bool) -> &'static str {
    if !enabled {
        ""
    } else if lossless {
        "_SQ"
    } else {
        "_HQ"
    }
}

pub struct NameArgs<'a> {
    pub template: &'a str,
    pub artist: &'a str,
    pub title: &'a str,
    pub album: &'a str,
    pub up: &'a str,
    pub bvid: &'a str,
    pub part: Option<u32>,
    pub fmt: &'a str,
    pub lossless: bool,
    pub tag_on: bool,
}

pub fn render(args: &NameArgs<'_>, tag: &str) -> String {
    let fields = [
        (
            "artist",
            if args.artist.is_empty() {
                "未知艺术家".to_owned()
            } else {
                args.artist.to_owned()
            },
        ),
        (
            "title",
            if args.title.is_empty() {
                "未命名".to_owned()
            } else {
                args.title.to_owned()
            },
        ),
        ("album", args.album.to_owned()),
        ("up", args.up.to_owned()),
        ("bvid", args.bvid.to_owned()),
        (
            "part",
            args.part
                .filter(|p| *p > 0)
                .map(|p| format!("P{p}"))
                .unwrap_or_default(),
        ),
        ("tag", tag.to_owned()),
        ("quality", tag.trim_start_matches('_').to_owned()),
        ("ext", args.fmt.to_owned()),
    ];
    let template = if args.template.is_empty() {
        DEFAULT_TEMPLATE
    } else {
        args.template
    };
    let mut out = template.to_owned();
    for (key, value) in fields {
        out = out.replace(&format!("{{{key}}}"), &value);
    }
    out = MULTI_SPACE.replace_all(&out, " ").into_owned();
    safe_filename(out.trim_matches(|c| " -_.".contains(c)), 160)
}

pub fn build_filename(args: &NameArgs<'_>) -> String {
    let tag = quality_tag(args.lossless, args.tag_on);
    let mut stem = render(args, tag);
    let ext = args.fmt.to_ascii_lowercase();
    if !stem.to_ascii_lowercase().ends_with(&format!(".{ext}")) {
        stem = format!("{stem}.{ext}");
    }
    stem
}

pub fn build_relpath(subdir: &str, args: &NameArgs<'_>) -> String {
    let name = build_filename(args);
    if subdir == "artist" && !args.artist.is_empty() {
        format!("{}/{}", safe_filename(args.artist, 60), name)
    } else {
        name
    }
}

pub fn clean_title(raw: &str) -> String {
    let stripped = NOISE.replace_all(raw, " ");
    let collapsed = MULTI_SPACE.replace_all(&stripped, " ").into_owned();
    collapsed
        .trim_matches(|c| " -_|｜.\t".contains(c))
        .trim()
        .to_owned()
}

fn looks_like_name(part: &str) -> bool {
    let part = part.trim();
    let len = part.chars().count();
    (1..=14).contains(&len) && !PROSE.is_match(part)
}

pub fn guess_title(raw: &str) -> String {
    if let Some(m) = BRACKET.find(raw) {
        return clean_title(m.as_str().trim_start_matches('《').trim_end_matches('》'));
    }
    let cleaned = clean_title(raw);
    let parts: Vec<&str> = DASH_SP
        .split(&cleaned)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() >= 2 {
        return clean_title(parts[parts.len() - 1]);
    }
    cleaned
}

pub fn guess_artist(raw: &str) -> String {
    if let Some(m) = BRACKET.find(raw) {
        let tail = &raw[m.end()..];
        for part in DASH_ANY.split(tail) {
            let part = clean_title(part);
            if looks_like_name(&part) {
                return part;
            }
        }
        let head = &raw[..m.start()];
        let head_parts: Vec<&str> = DASH_ANY.split(head).collect();
        for part in head_parts.into_iter().rev() {
            let part = clean_title(part);
            if looks_like_name(&part) {
                return part;
            }
        }
        return String::new();
    }
    let cleaned = clean_title(raw);
    let parts: Vec<&str> = DASH_SP
        .split(&cleaned)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() >= 2 && looks_like_name(parts[0]) {
        return clean_title(parts[0]);
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args<'a>(artist: &'a str, title: &'a str, fmt: &'a str) -> NameArgs<'a> {
        NameArgs {
            template: DEFAULT_TEMPLATE,
            artist,
            title,
            album: "",
            up: "某UP",
            bvid: "BV1bx411c7ux",
            part: Some(1),
            fmt,
            lossless: false,
            tag_on: true,
        }
    }

    #[test]
    fn template_and_tag() {
        assert_eq!(
            build_filename(&args("周杰伦", "晴天", "mp3")),
            "周杰伦 - 晴天_HQ.mp3"
        );
        let mut lossless = args("黄霄雲", "星辰大海", "flac");
        lossless.lossless = true;
        assert_eq!(build_filename(&lossless), "黄霄雲 - 星辰大海_SQ.flac");
        assert_eq!(
            build_relpath("artist", &lossless),
            "黄霄雲/黄霄雲 - 星辰大海_SQ.flac"
        );
        let mut off = args("甲", "乙", "wav");
        off.tag_on = false;
        assert_eq!(build_filename(&off), "甲 - 乙.wav");
        let mut custom = args("甲", "乙", "mp3");
        custom.template = "{artist}/{title}_{quality}.{ext}";
        custom.part = Some(2);
        assert_eq!(build_filename(&custom), "甲_乙_HQ.mp3");
        assert_eq!(
            build_filename(&args("", "", "mp3")),
            "未知艺术家 - 未命名_HQ.mp3"
        );
    }

    #[test]
    fn guesses_from_dirty_titles() {
        assert_eq!(
            guess_title("【Hi-Res无损】《晴天》- 周杰伦 -‘故事的小黄花’"),
            "晴天"
        );
        assert_eq!(
            guess_artist("【Hi-Res无损】《晴天》- 周杰伦 -‘故事的小黄花’"),
            "周杰伦"
        );
        assert_eq!(guess_title("周杰伦 - 晴天"), "晴天");
        assert_eq!(guess_artist("周杰伦 - 晴天"), "周杰伦");
        assert_eq!(guess_title("晴天"), "晴天");
        assert_eq!(guess_artist("晴天"), "");
        assert_eq!(clean_title("【4K修复】A - B"), "A - B");
        assert_eq!(guess_title("【MV】林俊杰《江南》"), "江南");
        assert_eq!(guess_artist("林俊杰 -《江南》"), "林俊杰");
    }
}
