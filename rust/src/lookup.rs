use std::time::Duration;

use anyhow::{Context, Result, ensure};
use netease_qq_music_api::{
    MusicClient,
    models::{Platform, Song as ProviderSong},
};
use reqwest::{Client, header::REFERER};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ranking::{self, Query, Song, Source};

fn from_provider(item: ProviderSong, source: Source) -> Song {
    Song {
        source,
        title: item.name,
        artist: item
            .artists
            .into_iter()
            .map(|a| a.name)
            .collect::<Vec<_>>()
            .join("、"),
        album: item.album.name,
        // netease-qq-music-api 0.1 的 Song 没有时长，按未知值处理。
        duration: 0,
        cover: item.pic_url,
    }
}

async fn search_music(
    client: &MusicClient,
    keyword: &str,
    platform: Platform,
    source: Source,
) -> Result<Vec<Song>> {
    let response = client
        .search()
        .song()
        .keyword(keyword)
        .limit(8)
        .platform(platform)
        .send()
        .await?;
    Ok(response
        .songs
        .into_iter()
        .map(|item| from_provider(item, source))
        .collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppleTrack {
    track_name: String,
    artist_name: String,
    #[serde(default)]
    collection_name: String,
    #[serde(default)]
    track_time_millis: u64,
    #[serde(default)]
    artwork_url100: String,
}

impl From<AppleTrack> for Song {
    fn from(track: AppleTrack) -> Self {
        Song {
            source: Source::Itunes,
            title: track.track_name,
            artist: track.artist_name.replace(" & ", "、"),
            album: track.collection_name,
            duration: track.track_time_millis.saturating_add(500) / 1000,
            cover: track.artwork_url100,
        }
    }
}

async fn search_itunes(http: &Client, keyword: &str) -> Result<Vec<Song>> {
    #[derive(Deserialize)]
    struct Response {
        results: Vec<AppleTrack>,
    }
    let response = http
        .get("https://itunes.apple.com/search")
        .query(&[
            ("term", keyword),
            ("media", "music"),
            ("entity", "song"),
            ("limit", "8"),
        ])
        .send()
        .await?
        .error_for_status()?
        .json::<Response>()
        .await?;
    Ok(response.results.into_iter().map(Song::from).collect())
}

// 与 Python 版共用的搜索端点。QQ 的 interval 是秒，网易云的 duration 是毫秒。
fn parse_songs(response: &Value, source: Source) -> Result<Vec<Song>> {
    let (list, artists_key) = match source {
        Source::Qq => ("/data/song/list", "singer"),
        Source::Netease => ("/result/songs", "artists"),
        Source::Itunes => unreachable!("iTunes 使用 AppleTrack"),
    };
    let items = response
        .pointer(list)
        .and_then(Value::as_array)
        .with_context(|| format!("缺少歌曲列表 {list}，接口状态码 {}", response["code"]))?;
    let mut songs = Vec::new();
    for item in items {
        let title = item["name"].as_str().unwrap_or_default().trim();
        if title.is_empty() {
            continue;
        }
        let artist = item[artists_key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["name"].as_str())
            .collect::<Vec<_>>()
            .join("、");
        let album = &item["album"];
        let (duration, cover) = if source == Source::Qq {
            let cover = album["mid"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|mid| format!("https://y.gtimg.cn/music/photo_new/T002R500x500M000{mid}.jpg"))
                .unwrap_or_default();
            (item["interval"].as_u64().unwrap_or_default(), cover)
        } else {
            let ms = item["duration"].as_u64().unwrap_or_default();
            (
                ms.saturating_add(500) / 1000,
                album["picUrl"].as_str().unwrap_or_default().to_owned(),
            )
        };
        songs.push(Song {
            source,
            title: title.to_owned(),
            artist,
            duration,
            cover,
            album: album["name"].as_str().unwrap_or_default().to_owned(),
        });
    }
    Ok(songs)
}

async fn search_catalog(http: &Client, keyword: &str, source: Source) -> Result<Vec<Song>> {
    let request = match source {
        Source::Qq => http
            .get("https://c.y.qq.com/soso/fcgi-bin/client_search_cp")
            .header(REFERER, "https://y.qq.com/")
            .query(&[
                ("w", keyword),
                ("format", "json"),
                ("n", "8"),
                ("p", "1"),
                ("cr", "1"),
                ("new_json", "1"),
                ("t", "0"),
            ]),
        Source::Netease => http
            .get("https://music.163.com/api/search/get/web")
            .header(REFERER, "https://music.163.com/")
            .query(&[
                ("s", keyword),
                ("type", "1"),
                ("limit", "8"),
                ("offset", "0"),
            ]),
        Source::Itunes => return search_itunes(http, keyword).await,
    };
    let response = request
        .send()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await?;
    parse_songs(&response, source)
}

async fn bounded(request: impl Future<Output = Result<Vec<Song>>>) -> Result<Vec<Song>> {
    tokio::time::timeout(Duration::from_secs(12), request)
        .await
        .context("查询超时")?
}

pub async fn lookup(query: Query, sdk: bool) -> Result<Value> {
    ensure!(!query.title.trim().is_empty(), "请输入歌名");
    let keyword = format!("{} {}", query.title, query.artist);
    let keyword = keyword.trim();
    let http = Client::builder()
        .user_agent("Mozilla/5.0 (compatible; bmusic-probe)")
        .build()?;
    let client = sdk.then(MusicClient::new);
    let fetch = async |source| match (&client, source) {
        (Some(c), Source::Qq) => search_music(c, keyword, Platform::Tencent, source).await,
        (Some(c), Source::Netease) => search_music(c, keyword, Platform::Netease, source).await,
        _ => search_catalog(&http, keyword, source).await,
    };
    let (qq, netease, itunes) = tokio::join!(
        bounded(fetch(Source::Qq)),
        bounded(fetch(Source::Netease)),
        bounded(fetch(Source::Itunes))
    );
    let mut songs = Vec::new();
    let mut sources = Vec::new();
    let mut available = false;
    for (source, response) in [
        (Source::Qq, qq),
        (Source::Itunes, itunes),
        (Source::Netease, netease),
    ] {
        match response {
            Ok(items) => {
                available = true;
                sources.push(json!({"source": source, "count": items.len()}));
                songs.extend(items);
            }
            Err(error) => sources.push(json!({"source": source, "error": error.to_string()})),
        }
    }
    ensure!(available, "全部元数据来源查询失败 {}", json!(sources));
    let mut items = ranking::rank(&query, songs);
    items.truncate(12);
    Ok(json!({"keyword": keyword, "sdk": sdk, "sources": sources, "items": items}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_queries_preserve_duration_and_artist() {
        let qq = json!({"data":{"song":{"list":[{"name":"曲目", "singer":[{"name":"甲"}],
            "interval":180, "album":{"name":"专辑", "mid":"abc"}}]}}});
        let netease = json!({"result":{"songs":[{"name":"曲目", "artists":[{"name":"甲"}],
            "duration":180200, "album":{"name":"专辑", "picUrl":"cover.jpg"}}]}});
        for (source, data) in [(Source::Qq, qq), (Source::Netease, netease)] {
            let songs = parse_songs(&data, source).unwrap();
            assert_eq!(songs[0].duration, 180);
            assert_eq!(songs[0].artist, "甲");
            assert!(!songs[0].cover.is_empty());
        }
    }

    #[test]
    fn provider_song_has_no_duration() {
        let raw = json!({"id":"1","name":"样本","pic_url":"test.jpg",
            "artists":[{"id":"a","name":"甲"},{"id":"b","name":"乙"}],
            "album":{"id":"2","name":"测试专辑"}});
        let item = from_provider(serde_json::from_value(raw).unwrap(), Source::Qq);
        assert_eq!(item.artist, "甲、乙");
        assert_eq!(item.duration, 0);
        assert_eq!(item.cover, "test.jpg");
    }

    #[test]
    fn itunes_milliseconds_become_seconds() {
        let raw = json!({"trackName":"样本","artistName":"甲 & 乙","trackTimeMillis":181600,
            "collectionName":"测试专辑","artworkUrl100":"cover.jpg"});
        let item: Song = serde_json::from_value::<AppleTrack>(raw).unwrap().into();
        assert_eq!(item.duration, 182);
        assert_eq!(item.artist, "甲、乙");
        assert_eq!(item.cover, "cover.jpg");
    }
}
