//! 与 bmusic/metadata.py 一致的候选字段和排序优先级。
use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Qq,
    Netease,
    Itunes,
}

#[derive(Debug, Serialize)]
pub struct Song {
    pub source: Source,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: u64,
    pub cover: String,
}

#[derive(Debug, Serialize)]
pub struct Candidate {
    #[serde(flatten)]
    pub song: Song,
    pub score: f64,
    pub same_as_album: bool,
}

#[derive(Default, Debug)]
pub struct Query {
    pub title: String,
    pub artist: String,
    pub seconds: u64,
    pub up: String,
    pub context: String,
}

pub fn normalize(text: &str) -> String {
    static PAREN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[（(\[【][^）)\]】]{0,40}[）)\]】]").unwrap());
    PAREN
        .replace_all(text, "")
        .chars()
        .filter(|c| !c.is_whitespace() && !"-_·・.,:;!?'\"“”‘’、/&\\|".contains(*c))
        .collect::<String>()
        .to_lowercase()
}

// 短歌名按最长连续公共片段分割，与 Python SequenceMatcher 的短文本规则一致。
fn matching_chars(a: &[char], b: &[char]) -> usize {
    let mut lengths = vec![0; b.len() + 1];
    let (mut left, mut right, mut longest) = (0, 0, 0);
    for (i, x) in a.iter().enumerate() {
        let mut previous = 0;
        for (j, y) in b.iter().enumerate() {
            let len = if x == y { previous + 1 } else { 0 };
            previous = lengths[j + 1];
            lengths[j + 1] = len;
            if len > longest {
                (left, right, longest) = (i + 1 - len, j + 1 - len, len);
            }
        }
    }
    if longest == 0 {
        return 0;
    }
    longest
        + matching_chars(&a[..left], &b[..right])
        + matching_chars(&a[left + longest..], &b[right + longest..])
}

fn name_bonus(names: &[String], value: &str, exact: u32, partial: u32) -> u32 {
    if value.is_empty() {
        return 0;
    }
    if names.iter().any(|name| name == value) {
        exact
    } else if names
        .iter()
        .any(|name| name.contains(value) || value.contains(name))
    {
        partial
    } else {
        0
    }
}

fn score(query: &Query, song: &Song) -> f64 {
    let title = normalize(&query.title);
    let other = normalize(&song.title);
    let mut points = if title.is_empty() || other.is_empty() {
        0.0
    } else if title == other {
        130.0
    } else if title.contains(&other) || other.contains(&title) {
        55.0
    } else {
        let a: Vec<_> = title.chars().take(256).collect();
        let b: Vec<_> = other.chars().take(256).collect();
        90.0 * matching_chars(&a, &b) as f64 / (a.len() + b.len()) as f64
    };

    let names: Vec<_> = song
        .artist
        .split(['、', '/', '&', ','])
        .map(normalize)
        .filter(|s| !s.is_empty())
        .collect();
    let artist = normalize(&query.artist);
    if artist.is_empty() {
        points += name_bonus(&names, &normalize(&query.up), 50, 25) as f64;
        let context = normalize(&query.context);
        if names
            .iter()
            .any(|n| n.chars().count() >= 2 && context.contains(n))
        {
            points += 40.0;
        }
    } else {
        points += name_bonus(&names, &artist, 70, 45) as f64;
    }
    if query.seconds > 0 && song.duration > 0 {
        points += match query.seconds.abs_diff(song.duration) {
            0..=2 => 90.0,
            3..=5 => 55.0,
            6..=12 => 20.0,
            13..=60 => 0.0,
            _ => -15.0,
        };
    }
    if !song.cover.is_empty() {
        points += 5.0;
    }
    if !song.album.is_empty() {
        points += 3.0;
    }
    (points * 10.0).round() / 10.0
}

pub fn rank(query: &Query, songs: Vec<Song>) -> Vec<Candidate> {
    let mut unique: Vec<Candidate> = Vec::new();
    for song in songs {
        let title = normalize(&song.title);
        let artist = normalize(&song.artist);
        if title.is_empty() {
            continue;
        }
        let candidate = Candidate {
            same_as_album: title == normalize(&song.album),
            score: score(query, &song),
            song,
        };
        if let Some(old) = unique.iter_mut().find(|item| {
            normalize(&item.song.title) == title && normalize(&item.song.artist) == artist
        }) {
            if (old.song.cover.is_empty() && !candidate.song.cover.is_empty())
                || (candidate.song.source == Source::Qq
                    && candidate.song.duration > old.song.duration.saturating_add(30))
            {
                *old = candidate;
            }
        } else {
            unique.push(candidate);
        }
    }
    unique.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(a.same_as_album.cmp(&b.same_as_album))
            .then(a.song.source.cmp(&b.song.source))
    });
    unique
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(source: Source, artist: &str, duration: u64) -> Song {
        Song {
            source,
            title: "雨夜".into(),
            artist: artist.into(),
            album: "测试专辑".into(),
            duration,
            cover: String::new(),
        }
    }

    #[test]
    fn ranks_context_and_duration_and_prefers_cover() {
        let query = Query {
            title: "雨夜【MV】".into(),
            seconds: 180,
            context: "小李作品集".into(),
            up: "小李".into(),
            ..Default::default()
        };
        let mut with_cover = song(Source::Itunes, "小李", 181);
        with_cover.cover = "https://example.invalid/cover".into();
        let candidates = rank(
            &query,
            vec![
                song(Source::Qq, "小王", 85),
                song(Source::Netease, "小李", 181),
                with_cover,
            ],
        );
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].song.source, Source::Itunes);
        assert_eq!(candidates[0].score, 318.0);
        assert_eq!(candidates[1].score, 118.0);
    }

    #[test]
    fn explicit_artist_overrides_up_and_context() {
        let query = Query {
            title: "雨夜".into(),
            artist: "小李".into(),
            up: "小王".into(),
            context: "小王作品集".into(),
            ..Default::default()
        };
        assert_eq!(score(&query, &song(Source::Qq, "小李、甲", 180)), 203.0);
        assert_eq!(score(&query, &song(Source::Qq, "小王", 180)), 133.0);
    }
}
