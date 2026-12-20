//! Host-work executor for the native module (`Answer::Later`).
//!
//! Fork slice (koko-windows-host): the module stages requests the
//! host runs — daemon HTTP, two-way WebSocket streams, and the
//! bounded storage payload — and each outcome returns to the
//! module's `parse`. This mirrors the Linux host's transport
//! choices (the same ureq agent shape as `host/linux`
//! `http_agent`) at preview scope: plain HTTP and socket streams,
//! storage files under one app-data directory. Streams that are
//! not sockets, surface capture, native/auth calls, continuations
//! and listeners are refused by name, never faked.
use exact_data_seam::{
    FailureKind, HttpScheduling, MAX_BODY_FROM_BYTES, MAX_HOST_WORK_BYTES, Message, Outcome,
    Request, Response,
};
use std::net::TcpStream;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;
use ureq::RequestExt;

/// How long a socket may stay silent before the carrier ends it
/// as a timeout; the module's retry then reopens it. (The seam
/// cannot carry a per-request idle deadline to a Rust module, so
/// the host owns this one.)
pub const SOCKET_IDLE: Duration = Duration::from_secs(45);

/// One open two-way socket.
pub type SocketConn = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>;

fn failed(kind: FailureKind, message: impl Into<String>) -> Outcome {
    Outcome::Failed {
        kind,
        message: message.into(),
    }
}

/// The carrier's per-app state: where `app:/` storage lives and
/// which network schemes the module's grants admit.
pub struct Carrier {
    data_dir: PathBuf,
    agent: ureq::Agent,
    fetch_schemes: Vec<String>,
    socket_schemes: Vec<String>,
}

impl Carrier {
    /// `grants` is the module's declared grant spec; only the
    /// `net.fetch` / `net.websocket` scheme lines gate transport
    /// here. Storage paths stay under the app-data directory.
    pub fn new(app_id: &str, grants: &str) -> Self {
        let data_dir = std::env::var_os("EXACT_WINDOWS_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let base = std::env::var_os("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir);
                base.join("exact-windows").join(app_id)
            });
        let schemes = |kind: &str| {
            grants
                .lines()
                .filter_map(|line| line.trim().strip_prefix(kind))
                .map(|rest| rest.trim().trim_end_matches(':').to_ascii_lowercase())
                .filter(|scheme| !scheme.is_empty())
                .collect()
        };
        Self {
            data_dir,
            agent: agent(),
            fetch_schemes: schemes("net.fetch"),
            socket_schemes: schemes("net.websocket"),
        }
    }

    fn admitted(&self, schemes: &[String], url: &str) -> bool {
        let scheme = url
            .split_once("://")
            .map_or("", |(scheme, _)| scheme)
            .to_ascii_lowercase();
        !scheme.is_empty() && schemes.iter().any(|granted| *granted == scheme)
    }

    /// Run one non-stream request to its outcome.
    pub fn execute(&self, request: &Request) -> Outcome {
        if let Some(payload) = &request.storage {
            return self.storage(payload);
        }
        if request.surface.is_some() {
            return failed(
                FailureKind::Unsupported,
                "surface capture is unavailable in the Windows preview",
            );
        }
        if request.continuation.is_some() || request.listen.is_some() {
            return failed(
                FailureKind::Unsupported,
                "continuations and listeners are unavailable in the Windows preview",
            );
        }
        if request.is_native() || request.is_auth() {
            return failed(
                FailureKind::Unsupported,
                "native and auth calls are unavailable in the Windows preview",
            );
        }
        if request.stream {
            return failed(
                FailureKind::Unsupported,
                "only two-way socket streams run in the Windows preview carrier",
            );
        }
        if !self.admitted(&self.fetch_schemes, &request.url) {
            return failed(
                FailureKind::Refused,
                format!(
                    "fetch outside the module's net.fetch grants: {}",
                    request.url
                ),
            );
        }
        self.http(request)
    }

    fn http(&self, request: &Request) -> Outcome {
        // A file body is read here, host-side, from app storage:
        // its bytes never crossed the module seam (LLP 1108 D6 R2).
        let body = match &request.body_from {
            Some(path) => match self.file_body(path) {
                Ok(body) => body,
                Err(outcome) => return outcome,
            },
            None => request.body.clone(),
        };
        let limit = match request.http {
            HttpScheduling::Independent { max_response_bytes } => max_response_bytes as u64,
            HttpScheduling::Ordered => MAX_HOST_WORK_BYTES as u64,
        };
        let mut builder = ureq::http::Request::builder()
            .method(request.method.as_str())
            .uri(&request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        let built = match builder.body(body) {
            Ok(built) => built,
            Err(error) => return failed(FailureKind::Refused, format!("bad request: {error}")),
        };
        // The module's deadline replaces the carrier's own global
        // one for this exchange, so an upload's 120 s is honoured
        // instead of cut at the agent's 15 s.
        let sent = match request.timeout_ms {
            Some(ms) => built
                .with_agent(&self.agent)
                .configure()
                .timeout_global(Some(Duration::from_millis(u64::from(ms))))
                .run(),
            None => self.agent.run(built),
        };
        match sent {
            Ok(mut response) => {
                let status = response.status().as_u16();
                let headers = response
                    .headers()
                    .iter()
                    .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_owned())))
                    .collect();
                match response.body_mut().with_config().limit(limit).read_to_vec() {
                    Ok(body) => Outcome::Response(Response {
                        status,
                        headers,
                        body,
                    }),
                    Err(error) => http_failure(error),
                }
            }
            Err(error) => http_failure(error),
        }
    }

    /// The bytes of an `app:/` file body, at most
    /// [`MAX_BODY_FROM_BYTES`]; anything else is refused by name,
    /// never sent as an empty body.
    fn file_body(&self, path: &str) -> Result<Vec<u8>, Outcome> {
        let Some(file) = self.app_path(path) else {
            return Err(failed(
                FailureKind::Refused,
                format!("exactBodyFrom path is outside app:/ storage: {path}"),
            ));
        };
        let size = std::fs::metadata(&file).map(|meta| meta.len());
        match size {
            Ok(size) if size > MAX_BODY_FROM_BYTES => Err(failed(
                FailureKind::Refused,
                format!("exactBodyFrom file is over {MAX_BODY_FROM_BYTES} bytes: {path}"),
            )),
            Ok(_) => std::fs::read(&file).map_err(|error| {
                failed(
                    FailureKind::NotFound,
                    format!("exactBodyFrom {path}: {error}"),
                )
            }),
            Err(error) => Err(failed(
                FailureKind::NotFound,
                format!("exactBodyFrom {path}: {error}"),
            )),
        }
    }

    /// Open a two-way socket stream. The caller parses the `open`
    /// message, then each frame, through the module.
    pub fn connect_socket(&self, request: &Request) -> Result<(SocketConn, String), Outcome> {
        if !self.admitted(&self.socket_schemes, &request.url) {
            return Err(failed(
                FailureKind::Refused,
                format!(
                    "socket outside the module's net.websocket grants: {}",
                    request.url
                ),
            ));
        }
        let mut builder =
            tungstenite::client::IntoClientRequest::into_client_request(request.url.as_str())
                .map_err(|error| {
                    failed(FailureKind::Refused, format!("bad socket url: {error}"))
                })?;
        for (name, value) in &request.headers {
            if let (Ok(name), Ok(value)) = (
                tungstenite::http::HeaderName::from_bytes(name.as_bytes()),
                tungstenite::http::HeaderValue::from_str(value),
            ) {
                builder.headers_mut().insert(name, value);
            }
        }
        if !request.protocols.is_empty() {
            if let Ok(value) =
                tungstenite::http::HeaderValue::from_str(&request.protocols.join(", "))
            {
                builder
                    .headers_mut()
                    .insert("sec-websocket-protocol", value);
            }
        }
        let (mut conn, response) = tungstenite::connect(builder)
            .map_err(|error| failed(FailureKind::Network, format!("socket connect: {error}")))?;
        let protocol = response
            .headers()
            .get("sec-websocket-protocol")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string();
        set_read_timeout(&mut conn, Duration::from_millis(30));
        Ok((conn, protocol))
    }

    /// The storage payload protocol: `{"version":1,"op":…,"args":…}`
    /// answered by a JSON reply envelope (`base64` for file reads).
    fn storage(&self, payload: &[u8]) -> Outcome {
        let reply = self.storage_reply(payload);
        Outcome::Storage(reply.to_string().into_bytes())
    }

    fn storage_reply(&self, payload: &[u8]) -> serde_json::Value {
        let parsed: serde_json::Value = match serde_json::from_slice(payload) {
            Ok(parsed) => parsed,
            Err(error) => return error_reply(&format!("storage payload: {error}")),
        };
        let op = parsed.get("op").and_then(|op| op.as_str()).unwrap_or("");
        let args = parsed.get("args").cloned().unwrap_or_default();
        let text_arg = |name: &str| {
            args.get(name)
                .and_then(|value| value.as_str())
                .map(str::to_string)
        };
        match op {
            "fs.readFile" => {
                let Some(path) = text_arg("path").and_then(|path| self.app_path(&path)) else {
                    return error_reply("fs.readFile path is outside app:/ storage");
                };
                match std::fs::read(&path) {
                    Ok(bytes) => serde_json::json!({
                        "ok": true,
                        "base64": exact_data_seam::encoding::base64(&bytes),
                    }),
                    Err(error) => error_reply(&format!("fs.readFile: {error}")),
                }
            }
            "fs.atomicWriteFile" => {
                let (Some(path), Some(text)) = (
                    text_arg("path").and_then(|path| self.app_path(&path)),
                    text_arg("text"),
                ) else {
                    return error_reply("fs.atomicWriteFile needs an app:/ path and text");
                };
                match write_atomic(&path, text.as_bytes()) {
                    Ok(()) => serde_json::json!({ "ok": true }),
                    Err(error) => error_reply(&format!("fs.atomicWriteFile: {error}")),
                }
            }
            "copyFile" => {
                let (Some(from), Some(to)) = (
                    text_arg("from").and_then(|path| self.read_path(&path)),
                    text_arg("to").and_then(|path| self.app_path(&path)),
                ) else {
                    return error_reply("copyFile needs a source and an app:/ destination");
                };
                let copied = to
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| std::fs::copy(&from, &to).map(|_| ()));
                match copied {
                    Ok(()) => serde_json::json!({ "ok": true }),
                    Err(error) => error_reply(&format!("copyFile: {error}")),
                }
            }
            other => error_reply(&format!("storage op {other} is unavailable in the preview")),
        }
    }

    /// An `app:/…` path under the data directory; traversal out
    /// of it is refused.
    fn app_path(&self, path: &str) -> Option<PathBuf> {
        let rest = path.strip_prefix("app:/")?;
        let mut joined = self.data_dir.clone();
        for component in Path::new(rest).components() {
            match component {
                Component::Normal(part) => joined.push(part),
                Component::CurDir => {}
                _ => return None,
            }
        }
        Some(joined)
    }

    /// A copy source: an `app:/` path, or an absolute local path
    /// the person picked (attachment staging).
    fn read_path(&self, path: &str) -> Option<PathBuf> {
        if path.starts_with("app:/") {
            self.app_path(path)
        } else if Path::new(path).is_absolute() {
            Some(PathBuf::from(path))
        } else {
            None
        }
    }
}

fn error_reply(message: &str) -> serde_json::Value {
    serde_json::json!({ "ok": false, "error": message })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp-write");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

fn http_failure(error: ureq::Error) -> Outcome {
    let kind = match error {
        ureq::Error::Timeout(_) => FailureKind::Timeout,
        ureq::Error::BodyExceedsLimit(_) | ureq::Error::LargeResponseHeader(..) => {
            FailureKind::Refused
        }
        _ => FailureKind::Network,
    };
    failed(kind, format!("HTTP request failed: {error}"))
}

/// The Linux host's agent shape: no redirects, bounded connect
/// and global deadlines, platform certificate verification.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(Duration::from_secs(15)))
        .proxy(None)
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

fn set_read_timeout(conn: &mut SocketConn, timeout: Duration) {
    use tungstenite::stream::MaybeTlsStream;
    match conn.get_mut() {
        MaybeTlsStream::Plain(stream) => {
            let _ = stream.set_read_timeout(Some(timeout));
        }
        MaybeTlsStream::Rustls(stream) => {
            let _ = stream.get_ref().set_read_timeout(Some(timeout));
        }
        _ => {}
    }
}

/// What one socket read produced.
pub enum SocketRead {
    /// A frame for the module's parse.
    Frame(Outcome),
    /// Nothing within the read timeout; pump again later.
    Idle,
    /// The stream ended; the outcome is its final parse input.
    Ended(Outcome),
}

/// Read one frame without blocking the carrier loop for long.
pub fn read_socket(conn: &mut SocketConn, protocol: &str) -> SocketRead {
    match conn.read() {
        Ok(tungstenite::Message::Text(text)) => SocketRead::Frame(Outcome::Message(Message {
            event: String::new(),
            id: String::new(),
            data: text.to_string(),
            coalesced: 0,
            protocol: protocol.into(),
            binary: None,
        })),
        Ok(tungstenite::Message::Binary(bytes)) => SocketRead::Frame(Outcome::Message(Message {
            event: String::new(),
            id: String::new(),
            data: String::new(),
            coalesced: 0,
            protocol: protocol.into(),
            binary: Some(bytes.to_vec()),
        })),
        Ok(tungstenite::Message::Close(frame)) => {
            let (code, reason) = frame.map_or((1005, String::new()), |frame| {
                (u16::from(frame.code), frame.reason.to_string())
            });
            SocketRead::Ended(Outcome::Closed {
                code,
                reason,
                was_clean: true,
            })
        }
        // Ping/pong are transport keepalive; tungstenite queues
        // the pong, the next write flushes it.
        Ok(_) => SocketRead::Idle,
        Err(tungstenite::Error::Io(error))
            if matches!(
                error.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            SocketRead::Idle
        }
        Err(tungstenite::Error::ConnectionClosed) => SocketRead::Ended(Outcome::Closed {
            code: 1006,
            reason: String::new(),
            was_clean: false,
        }),
        Err(error) => SocketRead::Ended(failed(
            FailureKind::Network,
            format!("socket read: {error}"),
        )),
    }
}

/// Send one staged socket operation.
pub fn write_socket(conn: &mut SocketConn, op: &exact_data_seam::SocketOp) -> Result<bool, String> {
    use exact_data_seam::SocketOp;
    let message = match op {
        SocketOp::Text(text) => tungstenite::Message::Text(text.clone().into()),
        SocketOp::Binary(bytes) => tungstenite::Message::Binary(bytes.clone().into()),
        SocketOp::Close { code, reason } => {
            let frame = tungstenite::protocol::CloseFrame {
                code: tungstenite::protocol::frame::coding::CloseCode::from(*code),
                reason: reason.clone().into(),
            };
            conn.close(Some(frame))
                .map_err(|error| format!("socket close: {error}"))?;
            return Ok(true);
        }
        _ => return Err("socket operation is not text, binary or close".into()),
    };
    conn.send(message)
        .map_err(|error| format!("socket send: {error}"))?;
    Ok(false)
}

/// Declared-fetch executor: the plan's own HTTP work (a `source`
/// with a `url`) runs on the same ureq agent shape as staged
/// module work, off the window thread; the answer wakes the loop
/// through the host mailbox. Only http/https run; anything else
/// is refused by name.
#[derive(Clone)]
pub struct FetchHttp {
    agent: ureq::Agent,
}

impl Default for FetchHttp {
    fn default() -> Self {
        Self { agent: agent() }
    }
}

impl FetchHttp {
    fn run(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
    ) -> exact_engine_api::Reply {
        use exact_engine_api::{FailureKind as Kind, Reply};
        let scheme = url
            .split_once("://")
            .map_or("", |(s, _)| s)
            .to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Reply::Failed {
                kind: Kind::Refused,
                message: format!("declared fetch scheme {scheme} is not http or https"),
            };
        }
        let mut builder = ureq::http::Request::builder().method(method).uri(url);
        for (name, value) in headers {
            builder = builder.header(name, value);
        }
        let built = match builder.body(body.to_vec()) {
            Ok(built) => built,
            Err(error) => {
                return Reply::Failed {
                    kind: Kind::Refused,
                    message: format!("bad declared fetch: {error}"),
                }
            }
        };
        match self.agent.run(built) {
            Ok(mut response) => {
                let status = response.status().as_u16();
                let headers = response
                    .headers()
                    .iter()
                    .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_owned())))
                    .collect();
                match response
                    .body_mut()
                    .with_config()
                    .limit(MAX_HOST_WORK_BYTES as u64)
                    .read_to_vec()
                {
                    Ok(body) => Reply::Response {
                        status,
                        headers,
                        body,
                    },
                    Err(error) => fetch_failure(error),
                }
            }
            Err(error) => fetch_failure(error),
        }
    }
}

fn fetch_failure(error: ureq::Error) -> exact_engine_api::Reply {
    use exact_engine_api::{FailureKind as Kind, Reply};
    let kind = match error {
        ureq::Error::Timeout(_) => Kind::Timeout,
        ureq::Error::BodyExceedsLimit(_) | ureq::Error::LargeResponseHeader(..) => Kind::Refused,
        _ => Kind::Network,
    };
    Reply::Failed {
        kind,
        message: format!("declared fetch failed: {error}"),
    }
}

impl display::Http for FetchHttp {
    fn submit(
        &mut self,
        work: &exact_engine_api::Work<exact_core_engine::Capability>,
        answer: display::HttpAnswer,
    ) {
        let http = self.clone();
        let (method, url, headers, body) = (
            work.method.clone(),
            work.url.clone(),
            work.headers.clone(),
            work.body.clone(),
        );
        std::thread::spawn(move || {
            answer.give(http.run(&method, &url, &headers, &body));
        });
    }

    fn fetch(&mut self, method: &str, url: &str, body: &[u8]) -> exact_engine_api::Reply {
        self.run(method, url, &[], body)
    }
}
