//! 扫码登录。B 站轮询密钥和 Cookie 仅由服务端持有。
use super::*;
use bpi_rs::login::LoginQrPollParams;
use qrcode::{Color, QrCode};

pub(super) type Sessions = moka::future::Cache<String, Arc<tokio::sync::Mutex<Option<String>>>>;

pub(super) fn sessions() -> Sessions {
    moka::future::Cache::builder()
        .max_capacity(32)
        .time_to_live(TimeSpan::from_secs(180))
        .build()
}

fn qr_rows(url: &str) -> Result<Vec<String>> {
    let link = reqwest::Url::parse(url)?;
    anyhow::ensure!(
        link.scheme() == "https"
            && link
                .host_str()
                .is_some_and(|h| h == "bilibili.com" || h.ends_with(".bilibili.com")),
        "二维码地址无效"
    );
    let code = QrCode::new(url.as_bytes())?;
    let w = code.width();
    Ok((0..w)
        .map(|y| {
            (0..w)
                .map(|x| {
                    if code[(x, y)] == Color::Dark {
                        '1'
                    } else {
                        '0'
                    }
                })
                .collect()
        })
        .collect())
}

pub(super) async fn handle(
    State(state): State<Arc<AppState>>,
    axum::Extension(pending): axum::Extension<Sessions>,
    Json(body): Json<Value>,
) -> Response {
    let mut response = process(&state, &pending, &body).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

async fn process(state: &AppState, pending: &Sessions, body: &Value) -> Response {
    if std::env::var("BILI_SESSDATA").is_ok_and(|s| !s.trim().is_empty()) {
        return err(
            StatusCode::CONFLICT,
            "登录由服务器的 BILI_SESSDATA 环境变量配置",
        );
    }
    let Ok(client) = bili::client("") else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "无法创建登录客户端");
    };
    if body["action"] == "generate" {
        let Ok(data) = client.login().qr_generate().await else {
            return err(StatusCode::BAD_GATEWAY, "无法获取 B 站二维码，请稍后重试");
        };
        let Ok(rows) = qr_rows(&data.url) else {
            return err(StatusCode::BAD_GATEWAY, "B 站返回的二维码无效");
        };
        let mut bytes = [0u8; 24];
        if getrandom::fill(&mut bytes).is_err() {
            return err(StatusCode::INTERNAL_SERVER_ERROR, "无法建立扫码会话");
        }
        let id = crate::util::hex_lower(&bytes);
        pending
            .insert(
                id.clone(),
                Arc::new(tokio::sync::Mutex::new(Some(data.qrcode_key))),
            )
            .await;
        return Json(json!({"session":id,"rows":rows})).into_response();
    }
    if body["action"] != "poll" {
        return err(StatusCode::BAD_REQUEST, "扫码操作无效");
    }
    let id = body["session"].as_str().unwrap_or_default();
    let expired = || Json(json!({"status":"expired"})).into_response();
    let Some(session) = pending.get(id).await else {
        return expired();
    };
    let mut guard = session.lock().await;
    let Some(key) = guard.as_ref() else {
        return expired();
    };
    let Ok(params) = LoginQrPollParams::new(key.clone()) else {
        return expired();
    };
    let Ok(result) = client.login().qr_poll(params).await else {
        return err(StatusCode::BAD_GATEWAY, "扫码状态查询失败，请刷新二维码");
    };
    match result.code {
        86101 => Json(json!({"status":"waiting"})).into_response(),
        86090 => Json(json!({"status":"scanned"})).into_response(),
        86038 => {
            guard.take();
            pending.invalidate(id).await;
            expired()
        }
        0 => {
            guard.take();
            pending.invalidate(id).await;
            let Some((_, session)) = result
                .cookies
                .into_iter()
                .find(|(key, v)| key == "SESSDATA" && !v.trim().is_empty())
            else {
                return err(StatusCode::BAD_GATEWAY, "B 站未返回登录信息，请重新扫码");
            };
            save_login(state, session).await
        }
        _ => err(StatusCode::BAD_GATEWAY, "扫码未完成，请刷新二维码"),
    }
}

#[test]
fn render_only_bilibili_qr() {
    let rows = qr_rows("https://passport.bilibili.com/test").unwrap();
    assert!(rows.len() >= 21 && rows.iter().all(|r| r.len() == rows.len()));
    assert!(qr_rows("https://bilibili.com.example.org/test").is_err());
}
