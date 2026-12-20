use bridge_platform::EndpointAuthority;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, protocol::WebSocketConfig};
use url::Url;
const MAX_BYTES: usize = 1024 * 1024;
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Target {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    #[serde(rename = "webSocketDebuggerUrl")]
    pub websocket_url: Option<String>,
}
/// Accept the official Desktop main renderer by URL semantics instead of a
/// package/build string. Embedded/remote pages and auxiliary targets remain
/// excluded by the scheme/host/path checks.
pub fn is_official_main_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    if url.scheme() != "app"
        || url.host_str() != Some("-")
        || url.path() != "/index.html"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    let entries: Vec<_> = url.query_pairs().collect();
    if entries.is_empty() {
        return url.query().is_none();
    }
    if entries.len() != 1 || entries[0].0 != "initialRoute" {
        return false;
    }
    let route = entries[0].1.as_ref();
    if matches!(route, "/" | "/local") {
        return true;
    }
    let Some((prefix, id)) = route
        .strip_prefix('/')
        .and_then(|value| value.split_once('/'))
    else {
        return false;
    };
    matches!(prefix, "local" | "c" | "o" | "dots" | "space" | "spaces")
        && !id.is_empty()
        && id.len() <= 248
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}
pub fn validate_websocket(raw: &str, authority: &EndpointAuthority) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|_| "Malformed CDP URL")?;
    if url.scheme() != "ws"
        || url.host_str() != Some("127.0.0.1")
        || url.port() != Some(authority.address.port())
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.path().starts_with("/devtools/page/")
    {
        return Err("CDP websocket is outside owned listener".into());
    }
    Ok(url)
}
pub fn main_target(targets: &[Target], authority: &EndpointAuthority) -> Result<Target, String> {
    scoped_main_target(targets, authority, None)
}
/// Once an operation owns a target, another open main window must neither
/// steal that operation nor make its existing session ambiguous.
pub fn scoped_main_target(
    targets: &[Target],
    authority: &EndpointAuthority,
    expected_id: Option<&str>,
) -> Result<Target, String> {
    let candidates: Vec<_> = targets
        .iter()
        .filter(|t| {
            t.kind == "page"
                && is_official_main_url(&t.url)
                && !t.id.is_empty()
                && expected_id.is_none_or(|id| t.id == id)
        })
        .collect();
    if candidates.len() != 1 {
        return Err("Expected exactly one supported main Desktop target".into());
    }
    let target = candidates[0];
    validate_websocket(
        target
            .websocket_url
            .as_deref()
            .ok_or("Missing target websocket")?,
        authority,
    )?;
    Ok(target.clone())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExecutionWorld {
    pub id: u64,
    pub unique_id: String,
}

/// CDP uniqueId survives multiple debugger connections to the same world but
/// changes on reload/process swap, even if target and numeric context IDs repeat.
fn execution_world(
    events: &VecDeque<Value>,
    frame_id: &str,
    name: Option<&str>,
) -> Option<ExecutionWorld> {
    let mut world: Option<ExecutionWorld> = None;
    for event in events {
        let params = &event["params"];
        match event["method"].as_str() {
            Some("Runtime.executionContextsCleared") => world = None,
            Some("Runtime.executionContextDestroyed") => {
                if world.as_ref().is_some_and(|current| {
                    params["executionContextId"].as_u64() == Some(current.id)
                        || params["executionContextUniqueId"].as_str() == Some(&current.unique_id)
                }) {
                    world = None;
                }
            }
            Some("Runtime.executionContextCreated") => {
                let context = &params["context"];
                let matches_world = name.map_or_else(
                    || context["auxData"]["isDefault"] == true,
                    |name| {
                        context["name"].as_str() == Some(name)
                            && context["auxData"]["isDefault"] == false
                    },
                );
                if context["auxData"]["frameId"].as_str() == Some(frame_id) && matches_world {
                    world = context["id"]
                        .as_u64()
                        .zip(context["uniqueId"].as_str().filter(|id| !id.is_empty()))
                        .map(|(id, unique_id)| ExecutionWorld {
                            id,
                            unique_id: unique_id.into(),
                        });
                }
            }
            _ => {}
        }
    }
    world
}

fn record_script_url(script_urls: &mut Vec<String>, event: &Value) {
    let Some(url) = event["params"]["url"].as_str() else {
        return;
    };
    if url.starts_with("app://-/assets/")
        && url.ends_with(".js")
        && url.len() <= 2048
        && script_urls.len() < 4096
        && !script_urls.iter().any(|existing| existing == url)
    {
        script_urls.push(url.to_owned());
    }
}
pub fn list_targets(authority: &EndpointAuthority) -> Result<Vec<Target>, String> {
    let mut stream = TcpStream::connect_timeout(&authority.address, Duration::from_secs(5))
        .map_err(|_| "CDP connect failed")?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|_| "CDP timeout setup failed")?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|_| "CDP timeout setup failed")?;
    write!(
        stream,
        "GET /json/list HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        authority.address
    )
    .map_err(|_| "CDP request failed")?;
    let mut response = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut expected_total = None;
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or("CDP target response deadline")?;
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|_| "CDP timeout setup failed")?;
        let mut chunk = [0u8; 8192];
        let count = stream
            .read(&mut chunk)
            .map_err(|_| "CDP target response timeout")?;
        if count == 0 {
            if expected_total.is_some_and(|total| response.len() != total) {
                return Err("Incomplete CDP response".into());
            }
            break;
        }
        response.extend_from_slice(&chunk[..count]);
        if response.len() > MAX_BYTES {
            return Err("CDP response oversized".into());
        }
        // Chromium may keep the HTTP connection alive despite Connection: close.
        // Stop at the declared body boundary rather than waiting for socket EOF.
        if let Some(end) = response.windows(4).position(|w| w == b"\r\n\r\n") {
            let headers = std::str::from_utf8(&response[..end]).map_err(|_| "Invalid CDP HTTP")?;
            let lengths: Vec<_> = headers
                .lines()
                .skip(1)
                .filter_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then_some(value.trim())
                })
                .collect();
            if lengths.len() > 1 {
                return Err("Ambiguous CDP content length".into());
            }
            if let Some(length) = lengths.first() {
                let length: usize = length.parse().map_err(|_| "Invalid CDP content length")?;
                let total = (end + 4)
                    .checked_add(length)
                    .ok_or("CDP response oversized")?;
                expected_total = Some(total);
                if total > MAX_BYTES {
                    return Err("CDP response oversized".into());
                }
                if response.len() > total {
                    return Err("Unexpected CDP response bytes".into());
                }
                if response.len() == total {
                    break;
                }
            }
        }
    }
    if response.len() > MAX_BYTES {
        return Err("CDP response oversized".into());
    }
    let split = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("Malformed CDP HTTP")?;
    let headers = std::str::from_utf8(&response[..split]).map_err(|_| "Invalid CDP HTTP")?;
    if !headers.starts_with("HTTP/1.1 200 ") && !headers.starts_with("HTTP/1.0 200 ") {
        return Err("CDP target listing failed".into());
    }
    if headers.to_ascii_lowercase().contains("transfer-encoding:") {
        return Err("Unsupported target response framing".into());
    }
    let targets: Vec<Target> =
        serde_json::from_slice(&response[split + 4..]).map_err(|_| "Invalid CDP target list")?;
    if targets.len() > 64 {
        return Err("Too many CDP targets".into());
    }
    Ok(targets)
}
pub struct CdpConnection {
    socket: WebSocket<TcpStream>,
    next_id: u64,
    events: VecDeque<Value>,
    script_urls: Vec<String>,
    debugger_enabled: bool,
    deadline: Duration,
    broken: bool,
}
impl CdpConnection {
    pub(crate) fn is_broken(&self) -> bool {
        self.broken
    }
    pub(crate) fn execution_world(
        &self,
        frame_id: &str,
        name: Option<&str>,
    ) -> Result<ExecutionWorld, String> {
        execution_world(&self.events, frame_id, name)
            .ok_or_else(|| "Desktop execution world identity unavailable".into())
    }
    pub(crate) fn finish_attach(&mut self) {
        // These events predate installation. Their final world identities were
        // consumed above; old clear/navigation notifications cannot invalidate
        // the freshly attached generation a second time.
        self.events.clear();
    }
    pub fn connect(target: &Target, authority: &EndpointAuthority) -> Result<Self, String> {
        let url = validate_websocket(
            target.websocket_url.as_deref().ok_or("Missing websocket")?,
            authority,
        )?;
        let stream = TcpStream::connect_timeout(&authority.address, Duration::from_secs(5))
            .map_err(|_| "CDP connect failed")?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| "CDP timeout failed")?;
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| "CDP timeout failed")?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_BYTES))
            .max_frame_size(Some(MAX_BYTES));
        let (socket, _) =
            tungstenite::client::client_with_config(url.as_str(), stream, Some(config))
                .map_err(|_| "CDP handshake failed")?;
        Ok(Self {
            socket,
            next_id: 1,
            events: VecDeque::new(),
            script_urls: Vec::new(),
            debugger_enabled: false,
            deadline: Duration::from_secs(5),
            broken: false,
        })
    }
    pub(crate) fn loaded_script_urls(&self) -> &[String] {
        &self.script_urls
    }
    pub(crate) fn enable_script_discovery(&mut self) -> Result<(), String> {
        if !self.debugger_enabled {
            self.command("Debugger.enable", json!({}))?;
            self.debugger_enabled = true;
        }
        Ok(())
    }
    pub(crate) fn disable_script_discovery(&mut self) -> Result<(), String> {
        if self.debugger_enabled {
            self.command("Debugger.disable", json!({}))?;
            self.debugger_enabled = false;
        }
        Ok(())
    }
    pub fn bring_to_front(&mut self) -> Result<(), String> {
        self.command("Page.bringToFront", json!({})).map(|_| ())
    }
    pub fn is_focused(&mut self) -> Result<bool, String> {
        let result = self.command(
            "Runtime.evaluate",
            json!({"expression":"document.hasFocus()", "returnByValue":true}),
        )?;
        Ok(result["result"]["value"] == true)
    }
    pub(crate) fn command(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.command_with_deadline(method, params, self.deadline)
    }
    pub(crate) fn command_with_deadline(
        &mut self,
        method: &str,
        params: Value,
        deadline: Duration,
    ) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).ok_or("CDP ID exhausted")?;
        if self
            .socket
            .send(Message::Text(
                json!({"id":id,"method":method,"params":params})
                    .to_string()
                    .into(),
            ))
            .is_err()
        {
            self.broken = true;
            return Err("CDP write failed".into());
        }
        let end = Instant::now() + deadline;
        while Instant::now() < end {
            self.socket
                .get_mut()
                .set_read_timeout(Some(
                    end.saturating_duration_since(Instant::now())
                        .max(Duration::from_millis(1)),
                ))
                .map_err(|_| "CDP timeout setup failed")?;
            let value = self.read_value()?;
            if value.get("id").and_then(Value::as_u64) == Some(id) {
                if value.get("error").is_some() {
                    return Err("CDP command rejected".into());
                }
                return value
                    .get("result")
                    .cloned()
                    .ok_or("Missing CDP result".into());
            }
            // Runtime/Debugger enable can stream large snapshots of existing
            // renderer state. Keep only bounded official asset URLs needed by
            // source discovery; diagnostics and unrelated events are discarded.
            if value["method"] == "Debugger.scriptParsed" {
                record_script_url(&mut self.script_urls, &value);
                continue;
            }
            if value["method"] == "Runtime.executionContextsCleared" {
                self.script_urls.clear();
            }
            // Runtime.enable also streams console/exception notifications,
            // including entries created before Bridge attached. They are not
            // Bridge events and must not fill the retained lifecycle queue.
            if matches!(
                value["method"].as_str(),
                Some(
                    "Runtime.executionContextCreated"
                        | "Runtime.executionContextDestroyed"
                        | "Runtime.executionContextsCleared"
                        | "Runtime.bindingCalled"
                )
            ) {
                if self.events.len() >= 128 {
                    return Err("CDP event queue overflow".into());
                }
                self.events.push_back(value);
            }
        }
        Err("CDP command deadline exceeded; reconcile mutations".into())
    }
    fn read_value(&mut self) -> Result<Value, String> {
        match self.read_message()? {
            Some(Message::Text(value)) => {
                serde_json::from_str(&value).map_err(|_| "Invalid CDP message".into())
            }
            None => Err("CDP reply timed out; reconcile mutations".into()),
            Some(_) => Ok(Value::Null),
        }
    }
    fn read_message(&mut self) -> Result<Option<Message>, String> {
        match self.socket.read() {
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Ok(Message::Close(_)) | Err(_) => {
                self.broken = true;
                Err("CDP connection closed or invalid frame".into())
            }
            Ok(message) => Ok(Some(message)),
        }
    }
    pub fn next_event(&mut self) -> Result<Value, String> {
        self.next_event_with_deadline(self.deadline)
    }
    pub fn next_event_with_deadline(&mut self, deadline: Duration) -> Result<Value, String> {
        if let Some(v) = self.events.pop_front() {
            return Ok(v);
        }
        self.socket
            .get_mut()
            .set_read_timeout(Some(deadline))
            .map_err(|_| "CDP timeout setup failed")?;
        match self.read_message()? {
            Some(Message::Text(value)) => {
                serde_json::from_str(&value).map_err(|_| "Invalid CDP event".into())
            }
            _ => Ok(Value::Null),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    fn read_http_request(stream: &mut TcpStream) {
        let mut header = Vec::new();
        while !header.ends_with(b"\r\n\r\n") {
            assert!(header.len() < 4096);
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            header.push(byte[0]);
        }
    }
    fn authority() -> EndpointAuthority {
        EndpointAuthority {
            address: "127.0.0.1:9222".parse().unwrap(),
            owner_pid: 1,
            executable: PathBuf::from("/official"),
            package_version: "v".into(),
        }
    }
    fn target(url: &str) -> Target {
        Target {
            id: "main".into(),
            kind: "page".into(),
            url: url.into(),
            websocket_url: Some("ws://127.0.0.1:9222/devtools/page/main".into()),
        }
    }
    #[test]
    fn loaded_module_discovery_keeps_only_bounded_official_asset_scripts() {
        let mut urls = Vec::new();
        record_script_url(
            &mut urls,
            &json!({"params":{"url":"app://-/assets/app-initial-a1.js"}}),
        );
        record_script_url(
            &mut urls,
            &json!({"params":{"url":"https://example.test/app.js"}}),
        );
        record_script_url(
            &mut urls,
            &json!({"params":{"url":"app://-/assets/app-initial-a1.js"}}),
        );
        record_script_url(
            &mut urls,
            &json!({"params":{"url":"app://-/assets/style.css"}}),
        );
        assert_eq!(urls, ["app://-/assets/app-initial-a1.js"]);
        urls.resize(4096, "app://-/assets/filler.js".into());
        record_script_url(
            &mut urls,
            &json!({"params":{"url":"app://-/assets/app-primary-b2.js"}}),
        );
        assert_eq!(urls.len(), 4096);
    }
    #[test]
    fn target_listing_completes_without_connection_close() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut a = authority();
        a.address = listener.local_addr().unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_http_request(&mut stream);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: keep-alive\r\n\r\n[]",
                )
                .unwrap();
            let _ = done_rx.recv_timeout(Duration::from_secs(7));
        });
        let started = Instant::now();
        let result = list_targets(&a);
        let _ = done_tx.send(());
        server.join().unwrap();
        assert!(result.unwrap().is_empty());
        assert!(started.elapsed() < Duration::from_secs(3));
    }
    #[test]
    fn target_listing_rejects_premature_eof() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut a = authority();
        a.address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_http_request(&mut stream);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n[]")
                .unwrap();
        });
        // Windows may report connection reset when the peer closes; either
        // way, a valid JSON prefix must never become an accepted short body.
        assert!(list_targets(&a).is_err());
        server.join().unwrap();
    }
    #[test]
    fn native_initial_route_windows_match_the_injected_guard_without_accepting_auxiliary_pages() {
        let cases = [
            "app://-/index.html",
            "app://-/index.html?initialRoute=%2Flocal",
            "app://-/index.html?initialRoute=%2Flocal%2Fthread-1",
            "app://-/index.html?initialRoute=%2F",
            "app://-/index.html?initialRoute=%2Fo%2Fchat1",
            "app://-/index.html?initialRoute=%2Fspace%2Fchat_1",
            "app://-/index.html?initialRoute=quick-chat",
            "app://-/index.html?initialRoute=%2Fdetached-window",
            "app://-/detached-window.html",
            "app://-/index.html?initialRoute=%2Fremote%2Fthread",
            "app://-/index.html?initialRoute=%2Flocal&initialRoute=%2Flocal",
            "app://-/index.html?unknown=1",
            "app://-/index.html?initialRoute=",
            "app://-/index.html?initialRoute=%2Flocal%2Fa%3FhostId%3Dremote",
            "https://example.com/index.html",
            "app://user@-/index.html",
            "app://-:123/index.html",
            "app://-/index.html#fragment",
            "app://-/index.html?",
        ];
        for url in &cases[..6] {
            assert!(is_official_main_url(url), "{url}");
        }
        for url in &cases[6..] {
            assert!(!is_official_main_url(url), "{url}");
        }
        let expected: Vec<_> = cases
            .iter()
            .map(|url| (url, is_official_main_url(url)))
            .collect();
        let script = format!(
            "const guard = {}; for (const [url, expected] of {}) if (guard(url) !== expected) throw Error(url);",
            include_str!("native-main-frame.js")
                .trim()
                .trim_end_matches(';'),
            serde_json::to_string(&expected).unwrap()
        );
        let output = std::process::Command::new("node")
            .arg("-e")
            .arg(script)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn rejects_auxiliary_and_ambiguous() {
        let a = authority();
        assert!(main_target(&[target("app://-/index.html?initialRoute=quick-chat")], &a).is_err());
        assert!(
            main_target(
                &[target("app://-/index.html"), target("app://-/index.html")],
                &a
            )
            .is_err()
        );
        assert!(main_target(&[target("app://-/index.html")], &a).is_ok());
    }
    #[test]
    fn existing_target_remains_owned_with_multiple_windows() {
        let a = authority();
        let mut other = target("app://-/index.html");
        other.id = "second".into();
        let targets = [target("app://-/index.html"), other];
        assert!(main_target(&targets, &a).is_err());
        assert_eq!(
            scoped_main_target(&targets, &a, Some("main")).unwrap().id,
            "main"
        );
        assert_eq!(
            scoped_main_target(&targets, &a, Some("second")).unwrap().id,
            "second"
        );
        assert!(scoped_main_target(&targets, &a, Some("closed-window")).is_err());
        let mut auxiliary = targets[1].clone();
        auxiliary.url = "app://-/index.html?initialRoute=quick-chat".into();
        assert!(scoped_main_target(&[auxiliary], &a, Some("second")).is_err());
    }
    #[test]
    fn world_identity_changes_on_reload_even_with_reused_context_id() {
        let created = |unique: &str, frame: &str, default: bool, name: &str| {
            json!({
                "method":"Runtime.executionContextCreated",
                "params":{"context":{"id":7,"uniqueId":unique,"name":name,
                    "auxData":{"frameId":frame,"isDefault":default}}}
            })
        };
        let mut events = VecDeque::from([created("old-document", "main", true, "")]);
        assert_eq!(
            execution_world(&events, "main", None).unwrap().unique_id,
            "old-document"
        );
        events.push_back(json!({"method":"Runtime.executionContextsCleared"}));
        assert!(execution_world(&events, "main", None).is_none());
        events.push_back(created("new-document", "main", true, ""));
        events.push_back(created("iframe", "child", true, ""));
        events.push_back(created("isolated", "main", false, "bridge"));
        assert_eq!(
            execution_world(&events, "main", None).unwrap().unique_id,
            "new-document"
        );
        assert_eq!(
            execution_world(&events, "main", Some("bridge"))
                .unwrap()
                .unique_id,
            "isolated"
        );
        events.push_back(json!({"method":"Runtime.executionContextDestroyed",
            "params":{"executionContextUniqueId":"new-document"}}));
        assert!(execution_world(&events, "main", None).is_none());
        assert!(execution_world(&events, "main", Some("bridge")).is_some());
        events.push_back(created("", "main", true, ""));
        assert!(execution_world(&events, "main", None).is_none());
    }
    #[test]
    fn rejects_foreign_websocket() {
        for u in [
            "ws://localhost:9222/devtools/page/a",
            "ws://127.0.0.1:9223/devtools/page/a",
            "ws://u@127.0.0.1:9222/devtools/page/a",
            "ws://127.0.0.1:9222/devtools/page/a?token=x",
        ] {
            assert!(validate_websocket(u, &authority()).is_err());
        }
    }
    #[test]
    fn fake_cdp_matches_reply_and_queues_events() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let request: Value =
                serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            ws.send(Message::Text(
                json!({"method":"Runtime.bindingCalled","params":{}})
                    .to_string()
                    .into(),
            ))
            .unwrap();
            ws.send(Message::Text(
                json!({"id":request["id"],"result":{"ok":true}})
                    .to_string()
                    .into(),
            ))
            .unwrap();
        });
        let mut a = authority();
        a.address = addr;
        let mut t = target("app://-/index.html");
        t.websocket_url = Some(format!("ws://{addr}/devtools/page/main"));
        let mut c = CdpConnection::connect(&t, &a).unwrap();
        assert_eq!(c.command("Runtime.enable", json!({})).unwrap()["ok"], true);
        assert_eq!(c.next_event().unwrap()["method"], "Runtime.bindingCalled");
        server.join().unwrap();
    }
    #[test]
    fn script_discovery_disables_debugger_after_collecting_urls() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            for method in ["Debugger.enable", "Debugger.disable"] {
                let request: Value =
                    serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
                assert_eq!(request["method"], method);
                ws.send(Message::Text(
                    json!({"id":request["id"],"result":{}}).to_string().into(),
                ))
                .unwrap();
            }
        });
        let mut a = authority();
        a.address = addr;
        let mut t = target("app://-/index.html");
        t.websocket_url = Some(format!("ws://{addr}/devtools/page/main"));
        let mut connection = CdpConnection::connect(&t, &a).unwrap();
        connection.enable_script_discovery().unwrap();
        connection.enable_script_discovery().unwrap();
        connection.disable_script_discovery().unwrap();
        connection.disable_script_discovery().unwrap();
        assert!(!connection.debugger_enabled);
        server.join().unwrap();
    }
    #[test]
    fn stalled_renderer_does_not_close_transport_or_replay_the_command() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (resumed, resume) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let first: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            resume.recv().unwrap();
            ws.send(Message::Text(
                json!({"id":first["id"],"result":{"stale":true}})
                    .to_string()
                    .into(),
            ))
            .unwrap();
            let next: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(next["method"], "Runtime.enable");
            ws.send(Message::Text(
                json!({"id":next["id"],"result":{"ready":true}})
                    .to_string()
                    .into(),
            ))
            .unwrap();
            ws.close(None).unwrap();
        });
        let mut authority = authority();
        authority.address = addr;
        let mut target = target("app://-/index.html");
        target.websocket_url = Some(format!("ws://{addr}/devtools/page/main"));
        let mut connection = CdpConnection::connect(&target, &authority).unwrap();
        assert!(
            connection
                .command_with_deadline("Runtime.evaluate", json!({}), Duration::from_millis(50))
                .is_err()
        );
        assert!(!connection.is_broken());
        resumed.send(()).unwrap();
        assert_eq!(
            connection.command("Runtime.enable", json!({})).unwrap()["ready"],
            true
        );
        assert!(connection.next_event().is_err());
        assert!(connection.is_broken());
        server.join().unwrap();
    }
    #[test]
    fn prior_console_events_cannot_overflow_or_hide_lifecycle_and_rpc_replies() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let request: Value =
                serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            for index in 0..256 {
                ws.send(Message::Text(json!({"method":"Runtime.consoleAPICalled","params":{"type":"log","args":[{"value":index}]}}).to_string().into())).unwrap();
            }
            for event in [
                json!({"method":"Runtime.executionContextsCleared"}),
                json!({"method":"Runtime.bindingCalled","params":{"name":"owned"}}),
            ] {
                ws.send(Message::Text(event.to_string().into())).unwrap();
            }
            ws.send(Message::Text(
                json!({"id":request["id"],"result":{"ok":true}})
                    .to_string()
                    .into(),
            ))
            .unwrap();
        });
        let mut a = authority();
        a.address = addr;
        let mut t = target("app://-/index.html");
        t.websocket_url = Some(format!("ws://{addr}/devtools/page/main"));
        let mut connection = CdpConnection::connect(&t, &a).unwrap();
        assert_eq!(
            connection.command("Runtime.enable", json!({})).unwrap()["ok"],
            true
        );
        assert_eq!(
            connection.next_event().unwrap()["method"],
            "Runtime.executionContextsCleared"
        );
        assert_eq!(
            connection.next_event().unwrap()["method"],
            "Runtime.bindingCalled"
        );
        assert!(connection.events.is_empty());
        server.join().unwrap();
    }
}
