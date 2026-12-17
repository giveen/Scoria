//! Owned legacy MCP HTTP/SSE transport. The stream and all POSTs share one close signal.
use reqwest::{Client, Response, Url, header::HeaderMap};
use rmcp::{
    RoleClient,
    service::{RxJsonRpcMessage, TxJsonRpcMessage},
    transport::Transport,
};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::watch;

const LIMIT: usize = 16 * 1024 * 1024;
fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
fn network(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

#[derive(Default)]
struct Events {
    line: Vec<u8>,
    data: String,
    kind: String,
    first: bool,
    cr: bool,
    bytes: usize,
    ready: VecDeque<(String, String)>,
    id: String,
    retry_ms: u64,
}
impl Events {
    fn new() -> Self {
        Self {
            first: true,
            retry_ms: 3000,
            ..Self::default()
        }
    }
    fn feed(&mut self, bytes: &[u8]) -> io::Result<()> {
        for &byte in bytes {
            if self.cr {
                self.cr = false;
                if byte == b'\n' {
                    continue;
                }
            }
            if byte == b'\n' || byte == b'\r' {
                self.cr = byte == b'\r';
                self.finish_line()?;
            } else {
                self.bytes += 1;
                if self.bytes > LIMIT {
                    return Err(invalid("MCP SSE event exceeds 16 MiB"));
                }
                self.line.push(byte);
            }
        }
        Ok(())
    }
    fn finish_line(&mut self) -> io::Result<()> {
        let bytes = std::mem::take(&mut self.line);
        let mut line = String::from_utf8_lossy(&bytes).into_owned();
        if self.first {
            self.first = false;
            if let Some(stripped) = line.strip_prefix('\u{feff}') {
                line = stripped.to_owned();
            }
        }
        if line.is_empty() {
            if !self.data.is_empty() {
                self.data.pop();
                self.ready.push_back((
                    if self.kind.is_empty() {
                        "message".into()
                    } else {
                        std::mem::take(&mut self.kind)
                    },
                    std::mem::take(&mut self.data),
                ));
            }
            self.kind.clear();
            self.bytes = 0;
        } else if !line.starts_with(':') {
            let (field, value) = line.split_once(':').unwrap_or((&line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => self.kind = value.into(),
                "data" => {
                    self.data.push_str(value);
                    self.data.push('\n');
                }
                "id" if !value.contains('\0') => self.id = value.into(),
                "retry" if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                    // Electron's Node EventSource uses setTimeout: zero and values
                    // beyond the signed 32-bit timer range become one millisecond.
                    self.retry_ms = value
                        .parse::<u64>()
                        .ok()
                        .filter(|delay| (1..=2_147_483_647).contains(delay))
                        .unwrap_or(1);
                }
                _ => (),
            }
        }
        Ok(())
    }
    fn reconnect(&mut self) {
        self.line.clear();
        self.data.clear();
        self.kind.clear();
        self.ready.clear();
        self.bytes = 0;
        self.cr = false;
        self.first = true;
    }
}

async fn closed(mut signal: watch::Receiver<bool>) {
    loop {
        if *signal.borrow() {
            return;
        }
        if signal.changed().await.is_err() {
            return;
        }
    }
}
fn endpoint(base: &Url, value: &str) -> io::Result<Url> {
    let target = base.join(value).map_err(network)?;
    if target.origin() != base.origin()
        || !target.username().is_empty()
        || target.password().is_some()
    {
        return Err(invalid(
            "MCP SSE endpoint origin does not match connection origin",
        ));
    }
    Ok(target)
}

pub(super) struct Sse {
    client: Client,
    base: Url,
    headers: HeaderMap,
    stream: Option<Response>,
    events: Events,
    endpoint: Arc<Mutex<Url>>,
    protocol: Arc<Mutex<Option<String>>>,
    initialize: Arc<Mutex<Option<serde_json::Value>>>,
    close: watch::Sender<bool>,
    signal: watch::Receiver<bool>,
}
impl Sse {
    pub(super) async fn connect(base: Url, headers: HeaderMap) -> io::Result<Self> {
        let origin = base.origin();
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                if attempt.previous().len() >= 10 {
                    attempt.error("MCP SSE redirect limit exceeded")
                } else if attempt.url().origin() != origin {
                    attempt.error("MCP SSE cross-origin redirect refused")
                } else {
                    attempt.follow()
                }
            }))
            .build()
            .map_err(network)?;
        let stream = Self::open(&client, &base, &headers, "").await?;
        let (close, signal) = watch::channel(false);
        let mut transport = Self {
            client,
            endpoint: Arc::new(Mutex::new(base.clone())),
            base,
            headers,
            stream: Some(stream),
            events: Events::new(),
            protocol: Arc::new(Mutex::new(None)),
            initialize: Arc::new(Mutex::new(None)),
            close,
            signal,
        };
        loop {
            let (kind, data) = transport
                .event()
                .await?
                .ok_or_else(|| invalid("MCP SSE closed before its endpoint"))?;
            if kind == "endpoint" {
                *transport.endpoint.lock().map_err(network)? = endpoint(&transport.base, &data)?;
                return Ok(transport);
            }
        }
    }
    async fn open(
        client: &Client,
        base: &Url,
        headers: &HeaderMap,
        id: &str,
    ) -> io::Result<Response> {
        let mut request = client
            .get(base.clone())
            .headers(headers.clone())
            .header("accept", "text/event-stream");
        if !id.is_empty() {
            request = request.header("last-event-id", id);
        }
        let response = request.send().await.map_err(|error| {
            if error.is_redirect() {
                invalid(error.to_string())
            } else {
                network(error)
            }
        })?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(invalid(format!(
                "MCP SSE returned HTTP {}",
                response.status()
            )));
        }
        let mime = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or_default()
            .trim();
        if mime != "text/event-stream" {
            return Err(invalid("MCP SSE response is not text/event-stream"));
        }
        Ok(response)
    }
    async fn event(&mut self) -> io::Result<Option<(String, String)>> {
        loop {
            if let Some(event) = self.events.ready.pop_front() {
                return Ok(Some(event));
            }
            let chunk = match self.stream.as_mut() {
                Some(stream) => stream.chunk().await.map_err(network)?,
                None => return Ok(None),
            };
            if let Some(bytes) = chunk {
                self.events.feed(&bytes)?;
            } else {
                return Ok(None);
            }
        }
    }
    async fn receive_inner(&mut self) -> io::Result<Option<RxJsonRpcMessage<RoleClient>>> {
        loop {
            match self.event().await {
                Ok(Some((kind, data))) if kind == "endpoint" => {
                    *self.endpoint.lock().map_err(network)? = endpoint(&self.base, &data)?;
                }
                Ok(Some((kind, data))) if kind == "message" => {
                    // Like the reference SDK, malformed messages are skipped;
                    // they cannot poison the next complete event or execute as instructions.
                    let Ok(raw) = serde_json::from_str::<serde_json::Value>(&data) else {
                        continue;
                    };
                    let Ok(message) = serde_json::from_value(raw.clone()) else {
                        continue;
                    };
                    let mut initialize = self.initialize.lock().map_err(network)?;
                    if initialize
                        .as_ref()
                        .is_some_and(|id| raw.get("id") == Some(id))
                    {
                        if let Some(version) = raw
                            .pointer("/result/protocolVersion")
                            .and_then(|v| v.as_str())
                        {
                            *self.protocol.lock().map_err(network)? = Some(version.into());
                        }
                        *initialize = None;
                    }
                    return Ok(Some(message));
                }
                Ok(Some(_)) => (),
                Err(error) if error.kind() == io::ErrorKind::InvalidData => return Err(error),
                Ok(None) | Err(_) => {
                    self.stream = None;
                    tokio::time::sleep(Duration::from_millis(self.events.retry_ms)).await;
                    self.events.reconnect();
                    match Self::open(&self.client, &self.base, &self.headers, &self.events.id).await
                    {
                        Ok(stream) => self.stream = Some(stream),
                        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                            return Err(error);
                        }
                        Err(_) => continue,
                    }
                }
            }
        }
    }
}
impl Transport<RoleClient> for Sse {
    type Error = io::Error;
    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleClient>,
    ) -> impl Future<Output = io::Result<()>> + Send + 'static {
        let client = self.client.clone();
        let endpoint = self.endpoint.clone();
        let mut headers = self.headers.clone();
        let protocol = self.protocol.clone();
        let initialize = self.initialize.clone();
        let signal = self.signal.clone();
        async move {
            let raw = serde_json::to_value(item).map_err(network)?;
            if raw["method"] == "initialize" {
                *initialize.lock().map_err(network)? = raw.get("id").cloned();
            }
            if let Some(version) = protocol.lock().map_err(network)?.as_ref() {
                headers.insert("mcp-protocol-version", version.parse().map_err(network)?);
            }
            let target = endpoint.lock().map_err(network)?.clone();
            let request = client
                .post(target)
                .headers(headers)
                .header("content-type", "application/json")
                .json(&raw)
                .send();
            tokio::select! {
                biased;
                _ = closed(signal) => Err(invalid("MCP SSE transport closed")),
                result = request => { result.map_err(network)?.error_for_status().map_err(network)?; Ok(()) },
            }
        }
    }
    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleClient>> {
        let signal = self.signal.clone();
        tokio::select! { biased; _ = closed(signal) => None, result = self.receive_inner() => result.ok().flatten() }
    }
    async fn close(&mut self) -> io::Result<()> {
        let _ = self.close.send(true);
        self.stream = None;
        Ok(())
    }
}
impl Drop for Sse {
    fn drop(&mut self) {
        let _ = self.close.send(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn events_survive_every_utf8_and_crlf_fragment_boundary() {
        let source = "\u{feff}:keepalive\r\nevent: endpoint\rdata: /messages?session=火山\r\rdata: {\"x\":\r\ndata: \"🦆\"}\r\n\r\nid: owned\nretry: 17\n\n";
        for at in 0..=source.len() {
            let mut events = Events::new();
            events.feed(&source.as_bytes()[..at]).unwrap();
            events.feed(&source.as_bytes()[at..]).unwrap();
            assert_eq!(
                events.ready,
                VecDeque::from([
                    ("endpoint".into(), "/messages?session=火山".into()),
                    ("message".into(), "{\"x\":\n\"🦆\"}".into())
                ])
            );
            assert_eq!(events.id, "owned");
            assert_eq!(events.retry_ms, 17);
        }
    }
    #[test]
    fn endpoint_cannot_export_headers_to_another_origin() {
        let base = Url::parse("https://example.com/sse").unwrap();
        assert_eq!(
            endpoint(&base, "/messages?a=1").unwrap().as_str(),
            "https://example.com/messages?a=1"
        );
        for target in [
            "http://example.com/messages",
            "https://elsewhere.invalid/messages",
            "//example.com:444/messages",
            "https://user:pass@example.com/messages",
        ] {
            assert!(endpoint(&base, target).is_err());
        }
        let mut events = Events::new();
        assert!(events.feed(&vec![b'a'; LIMIT + 1]).is_err());
    }
}
