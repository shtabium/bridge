//! Content-free Core wakeups. Durable feeds remain the source of truth.
use futures_util::StreamExt;

#[derive(Default)]
pub(crate) struct Decoder {
    pending: Vec<u8>,
    event: String,
    cursor: Option<String>,
}
pub(crate) fn valid_cursor(value: &str) -> bool {
    let mut parts = value.split('.');
    parts.next() == Some("v1")
        && [19, 10].into_iter().all(|max| {
            parts.next().is_some_and(|v| {
                !v.is_empty()
                    && v.len() <= max
                    && (v == "0" || !v.starts_with('0'))
                    && v.bytes().all(|b| b.is_ascii_digit())
            })
        })
        && parts.next().is_none()
}
impl Decoder {
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<Vec<String>, String> {
        let mut changes = Vec::new();
        for &byte in bytes {
            if byte != b'\n' {
                if self.pending.len() >= 8192 {
                    return Err("Core event line exceeded its limit".into());
                }
                self.pending.push(byte);
                continue;
            }
            let line = std::str::from_utf8(&self.pending)
                .map_err(|_| "Invalid Core event encoding")?
                .trim_end_matches('\r');
            if line.is_empty() {
                if matches!(self.event.as_str(), "ready" | "changed") {
                    changes.push(
                        self.cursor
                            .take()
                            .filter(|v| valid_cursor(v))
                            .ok_or("Invalid Core event cursor")?,
                    );
                } else if matches!(
                    self.event.as_str(),
                    "access_changed" | "reauth_required" | "unavailable"
                ) {
                    return Err("Core event stream requires reconnect".into());
                }
                self.event.clear();
                self.cursor = None;
            } else if let Some(value) = line.strip_prefix("event:") {
                self.event = value.trim_start_matches(' ').into();
            } else if let Some(value) = line.strip_prefix("id:") {
                self.cursor = Some(value.trim_start_matches(' ').into());
            }
            self.pending.clear();
        }
        Ok(changes)
    }
}
pub(crate) async fn consume(
    response: reqwest::Response,
    mut changed: impl FnMut(String),
    active: impl Fn() -> bool,
) -> Result<(), String> {
    if !response.status().is_success()
        || response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_none_or(|v| v.split(';').next() != Some("text/event-stream"))
    {
        return Err("Core event stream unavailable".into());
    }
    let mut stream = response.bytes_stream();
    let mut decoder = Decoder::default();
    let mut heartbeat = tokio::time::interval(std::time::Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = heartbeat.tick() => { if !active() { return Ok(()); } },
            chunk = stream.next() => {
                let Some(chunk) = chunk else { return Ok(()); };
                for cursor in decoder.push(&chunk.map_err(|_| "Core event stream interrupted")?)? {
                    if !active() { return Ok(()); }
                    changed(cursor);
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragmented_wakeups_are_bounded_and_require_owned_cursor_shape() {
        let mut d = Decoder::default();
        assert!(d.push(b"retry: 5000\r\n\r\nid: v1.1.").unwrap().is_empty());
        assert_eq!(
            d.push(b"0\r\nevent: ready\r\ndata: {\"repair\":true}\r\n\r\n")
                .unwrap(),
            ["v1.1.0"]
        );
        assert_eq!(
            d.push(b": heartbeat\n\nid: v1.2.0\nevent: changed\ndata: {}\n\n")
                .unwrap(),
            ["v1.2.0"]
        );
        assert!(d.push(b"id: secret\nevent: changed\n\n").is_err());
        assert!(Decoder::default().push(&vec![b'a'; 8193]).is_err());
        assert!(
            Decoder::default()
                .push(b"event: reauth_required\ndata: {}\n\n")
                .is_err()
        );
        for value in ["v1.01.0", "v2.1.0", "v1.1.0.extra", "v1.-1.0"] {
            assert!(!valid_cursor(value));
        }
    }
}

#[cfg(test)]
mod http_tests {
    #[tokio::test]
    async fn authenticated_stream_resumes_cursor_and_cancels_without_another_event() {
        use axum::{Router, body::Body, http::HeaderMap, response::Response, routing::get};
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            crate::hosted::CoreClient::new(&format!("http://{}", listener.local_addr().unwrap()))
                .unwrap();
        let app = Router::new().route(
            "/v1/events",
            get(|headers: HeaderMap| async move {
                assert_eq!(headers["authorization"], "Bearer owned-events-token");
                assert_eq!(headers["last-event-id"], "v1.8.0");
                let chunks = futures_util::stream::iter([
                    Ok::<_, std::io::Error>("id: v1.9."),
                    Ok("0\nevent: changed\ndata: {}\n\n"),
                ]);
                let stream = chunks.chain(futures_util::stream::pending());
                Response::builder()
                    .header("content-type", "text/event-stream; charset=utf-8")
                    .body(Body::from_stream(stream))
                    .unwrap()
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let active = Arc::new(AtomicBool::new(true));
        let stop = active.clone();
        let mut cursors = vec![];
        tokio::time::timeout(
            std::time::Duration::from_secs(3),
            client.events(
                "owned-events-token",
                Some("v1.8.0"),
                |cursor| {
                    cursors.push(cursor);
                    stop.store(false, Ordering::SeqCst);
                },
                || active.load(Ordering::SeqCst),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(cursors, ["v1.9.0"]);
        server.abort();
    }
    use futures_util::StreamExt;
}
