//! Minimal Discord REST client over `wasi:http`.

use serde_json::{Value, json};
use wasip3::http::{
    client,
    types::{Fields, Method, Request, RequestOptions, Response, Scheme},
};
use wasip3::{wit_future, wit_stream};

const API: &str = "/api/v10";
const HOST: &str = "discord.com";
const TIMEOUT_NS: u64 = 10_000_000_000;
const MAX_BODY: usize = 1 << 20;

pub enum Error {
    /// Discord asked us to wait this many seconds.
    RateLimited(u64),
    Failed(String),
}

fn fail(what: impl std::fmt::Debug) -> Error {
    Error::Failed(format!("{what:?}"))
}

async fn request(
    method: Method,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Result<Value, Error> {
    let mut headers = vec![(
        "user-agent".to_string(),
        format!("DiscordBot (NexusDiscord, {})", env!("CARGO_PKG_VERSION")).into_bytes(),
    )];
    if let Some(token) = token {
        headers.push(("authorization".into(), format!("Bot {token}").into_bytes()));
    }
    let bytes = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
    if !bytes.is_empty() {
        headers.push(("content-type".into(), b"application/json".to_vec()));
        headers.push((
            "content-length".into(),
            bytes.len().to_string().into_bytes(),
        ));
    }
    let headers = Fields::from_list(&headers).map_err(fail)?;

    let options = RequestOptions::new();
    options
        .set_connect_timeout(Some(TIMEOUT_NS))
        .map_err(fail)?;
    options
        .set_first_byte_timeout(Some(TIMEOUT_NS))
        .map_err(fail)?;
    options
        .set_between_bytes_timeout(Some(TIMEOUT_NS))
        .map_err(fail)?;

    let (mut body_tx, body_rx) = wit_stream::new();
    let (trailers_tx, trailers_rx) = wit_future::new(|| Ok(None));
    let (req, transmit) = Request::new(headers, Some(body_rx), trailers_rx, Some(options));
    req.set_method(&method).map_err(fail)?;
    req.set_scheme(Some(&Scheme::Https)).map_err(fail)?;
    req.set_authority(Some(HOST)).map_err(fail)?;
    req.set_path_with_query(Some(path)).map_err(fail)?;

    // The host reads the body while the request is in flight, so drive both together.
    let write = async move {
        if !bytes.is_empty() {
            body_tx.write_all(bytes).await;
        }
        drop(body_tx);
        drop(trailers_tx);
    };
    let (response, ()) = futures::join!(client::send(req), write);
    drop(transmit);
    let response = response.map_err(fail)?;

    let status = response.get_status_code();
    let (done_tx, done_rx) = wit_future::new(|| Ok(()));
    let (mut stream, trailers) = Response::consume_body(response, done_rx);
    let mut data = Vec::new();
    loop {
        let (result, chunk) = stream.read(Vec::with_capacity(8192)).await;
        data.extend_from_slice(&chunk);
        if data.len() > MAX_BODY {
            return Err(Error::Failed("response too large".into()));
        }
        if matches!(result, wasip3::wit_bindgen::StreamResult::Dropped) {
            break;
        }
    }
    trailers.await.map_err(fail)?;
    drop(done_tx);

    let value: Value = serde_json::from_slice(&data).unwrap_or(Value::Null);
    match status {
        200..=299 => Ok(value),
        429 => {
            let wait = value["retry_after"].as_f64().unwrap_or(5.0).ceil() as u64;
            Err(Error::RateLimited(wait.max(1)))
        }
        _ => Err(Error::Failed(format!(
            "HTTP {status}: {}",
            value["message"].as_str().unwrap_or("no details")
        ))),
    }
}

/// Messages newer than `after`, or just the latest one when `after` is `None`.
pub async fn messages(
    token: &str,
    channel: &str,
    after: Option<&str>,
) -> Result<Vec<Value>, Error> {
    let query = match after {
        Some(id) => format!("after={id}&limit=50"),
        None => "limit=1".to_string(),
    };
    let path = format!("{API}/channels/{channel}/messages?{query}");
    let value = request(Method::Get, &path, Some(token), None).await?;
    let mut list = value.as_array().cloned().unwrap_or_default();
    list.sort_by_key(|m| m["id"].as_str().and_then(|id| id.parse::<u64>().ok()));
    Ok(list)
}

pub async fn send_as_bot(token: &str, channel: &str, content: &str) -> Result<(), Error> {
    let path = format!("{API}/channels/{channel}/messages");
    let body = json!({ "content": content, "allowed_mentions": { "parse": [] } });
    request(Method::Post, &path, Some(token), Some(body))
        .await
        .map(drop)
}

pub async fn send_as_player(webhook_url: &str, player: &str, content: &str) -> Result<(), Error> {
    // Config validation guarantees this prefix.
    let path = webhook_url.trim_start_matches("https://discord.com");
    // Discord rejects webhook names containing these words.
    let lower = player.to_ascii_lowercase();
    let username = if lower.contains("discord") || lower.contains("clyde") {
        "Player"
    } else {
        player
    };
    let body = json!({
        "username": username,
        "avatar_url": format!("https://mc-heads.net/avatar/{player}/64"),
        "content": content,
        "allowed_mentions": { "parse": [] },
    });
    request(Method::Post, path, None, Some(body))
        .await
        .map(drop)
}
