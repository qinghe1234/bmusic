mod bili;
mod config;
mod convert;
mod lookup;
mod media;
mod naming;
mod ranking;
mod task_store;
mod tasks;
mod util;
mod web;

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use clap::{Parser, Subcommand};
use lofty::prelude::{Accessor, AudioFile, TaggedFileExt};
use serde_json::{Value, json};

#[derive(Parser)]
#[command(about = "bmusic · B 站音乐搜索、试听与下载（Rust 版）")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 启动内嵌网页和 HTTP 接口
    #[command(alias = "server")]
    Serve {
        #[arg(long, env = "BMUSIC_HOST", default_value = "127.0.0.1")]
        host: IpAddr,
        #[arg(long, env = "BMUSIC_PORT", default_value_t = 8771)]
        port: u16,
    },
    /// 进行 B 站视频搜索
    Search {
        keyword: String,
        #[arg(short, long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
        page: u32,
        #[arg(short = 'n', long, default_value_t = 10, value_parser = clap::value_parser!(u8).range(1..=50))]
        limit: u8,
    },
    /// 按 BV 号或视频链接查看分 P 和音轨信息，可传入同一视频的多个链接
    Video {
        #[arg(required = true)]
        targets: Vec<String>,
        /// 优先于链接中的 ?p= 参数
        #[arg(short = 'P', long, value_parser = clap::value_parser!(u32).range(1..))]
        part: Option<u32>,
    },
    /// 按歌名匹配三方曲目信息
    Lookup {
        title: String,
        /// 改用 netease-qq-music-api 对照 QQ 和网易云的查询结果
        #[arg(long)]
        sdk: bool,
        #[arg(long, default_value = "")]
        artist: String,
        #[arg(long, default_value_t = 0)]
        seconds: u64,
        #[arg(long, default_value = "")]
        up: String,
        #[arg(long, default_value = "")]
        context: String,
    },
    /// 读取本地音频的现有标签、封面数量、时长及码率
    Tags { path: PathBuf },
    /// 下载 B 站视频音频为音乐文件（BV 号 / 视频链接 / b23.tv 短链，可多个）
    Download {
        #[arg(required = true)]
        targets: Vec<String>,
        /// 输出格式：auto 选择账号可用的最高音质，或 mp3 / m4a / flac / wav / aac / opus
        #[arg(short, long, default_value = "auto")]
        format: String,
        /// 保存目录（默认取 BMUSIC_OUT 或 ~/Music/bilibili）
        #[arg(short, long, env = "BMUSIC_OUT")]
        out: Option<PathBuf>,
        /// 优先于链接中的 ?p= 参数；多个目标时全部使用该分 P
        #[arg(short = 'P', long, value_parser = clap::value_parser!(u32).range(1..))]
        part: Option<u32>,
    },
}

fn tags(path: PathBuf) -> Result<Value> {
    let file = lofty::read_from_path(path)?;
    let tag = file.primary_tag().or_else(|| file.first_tag());
    let properties = file.properties();
    Ok(json!({
        "title": tag.and_then(Accessor::title),
        "artist": tag.and_then(Accessor::artist),
        "album": tag.and_then(Accessor::album),
        "pictures": tag.map_or(0, |t| t.pictures().len()),
        "duration_ms": properties.duration().as_millis(),
        "bitrate_kbps": properties.audio_bitrate(),
    }))
}

#[tokio::main]
async fn main() -> Result<()> {
    let output = match Cli::parse().command {
        Command::Serve { host, port } => return web::serve(SocketAddr::new(host, port)).await,
        Command::Search {
            keyword,
            page,
            limit,
        } => bili::Bili::new()?.search(keyword, page, limit).await?,
        Command::Video { targets, part } => bili::Bili::new()?.videos(targets, part).await?,
        Command::Lookup {
            title,
            sdk,
            artist,
            seconds,
            up,
            context,
        } => {
            lookup::lookup(
                ranking::Query {
                    title,
                    artist,
                    seconds,
                    up,
                    context,
                },
                sdk,
            )
            .await?
        }
        Command::Tags { path } => tags(path)?,
        Command::Download {
            targets,
            format,
            out,
            part,
        } => {
            let state = Arc::new(tasks::AppState::new_with_out(out)?);
            let mut rows = Vec::new();
            let mut failed = 0;
            for target in targets {
                match tasks::cli_download(&state, &target, part, &format).await {
                    Ok(view) => rows.push(view),
                    Err(error) => {
                        failed += 1;
                        rows.push(json!({"ok": false, "target": target, "error": error}));
                    }
                }
            }
            let output = if rows.len() == 1 {
                rows.remove(0)
            } else {
                json!({"items": rows, "failed": failed})
            };
            println!("{}", serde_json::to_string_pretty(&output)?);
            if failed > 0 {
                std::process::exit(1);
            }
            return Ok(());
        }
    };
    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}
