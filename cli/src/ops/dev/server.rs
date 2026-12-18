//! Loopback HTTP dev server with run-unique generations, `routes.json` resolution,
//! and response-only reload injection so `exact-static-web` stays untouched (LLP 1199 D4).

use exact_op::Verdict;
use rustix::event::{poll, PollFd, PollFlags};
use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(not(windows))]
use std::io::{pipe as shutdown_pair, PipeReader as Stop, PipeWriter as Wake};
#[cfg(windows)]
use std::net::{TcpStream as Stop, TcpStream as Wake};

// Winsock can wait only on sockets. Reserve both ends before serving so
// shutdown still works when the process can't open another descriptor.
#[cfg(windows)]
fn shutdown_pair() -> std::io::Result<(Stop, Wake)> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    let wake = TcpStream::connect(listener.local_addr()?)?;
    let (stop, peer) = listener.accept()?;
    if peer != wake.local_addr()? {
        return Err(std::io::Error::other("unexpected shutdown peer"));
    }
    Ok((stop, wake))
}

const MAX_CONNECTIONS: usize = 32;
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_HEADER_LINE: usize = 8 * 1024;
const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_HEADERS: usize = 64;
const MAX_STATIC_FILE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, serde::Deserialize)]
pub struct RouteRow {
    #[serde(alias = "url")]
    pub pattern: String,
    pub document: Option<String>,
    #[serde(default)]
    param_map: String,
    pub status: Option<u16>,
    pub redirect: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct ActiveState {
    revision: String,
    dir: Option<PathBuf>,
    routes: Arc<[RouteRow]>,
    error_html: Option<Arc<str>>,
}

struct Publication {
    active: Mutex<ActiveState>,
    changed: Condvar,
}

pub struct BuildOutcome {
    pub source_paths: Vec<PathBuf>,
    pub passed: bool,
    pub revision: String,
    pub summary: String,
    pub warnings: Vec<String>,
}

pub struct DevServer {
    app: PathBuf,
    run_id: String,
    run_root: PathBuf,
    port: u16,
    generation: u64,
    retained: Vec<PathBuf>,
    session: exact_static_web::DevSession,
    state: Arc<Publication>,
    worker: Option<(Wake, JoinHandle<()>)>,
}

impl DevServer {
    pub fn bind(app: PathBuf, requested_port: Option<u16>) -> Result<Self, String> {
        let listener = match requested_port {
            Some(port) => TcpListener::bind(("127.0.0.1", port))
                .map_err(|e| format!("cannot bind 127.0.0.1:{port}: {e}"))?,
            None => bind_range(8765, 8864)?,
        };
        let port = listener
            .local_addr()
            .map_err(|e| format!("read bound port: {e}"))?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("configure listener: {e}"))?;
        let (stop, wake) = shutdown_pair().map_err(|e| format!("create shutdown pair: {e}"))?;

        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let run_id = format!("{}-{now_ms}", std::process::id());
        let web_root = super::dev_cache(&app, "dev-web");
        prune_stale_runs(&web_root);
        let run_root = web_root.join(format!("run-{run_id}"));
        fs::create_dir_all(&run_root).map_err(|e| format!("create {}: {e}", run_root.display()))?;

        let state = Arc::new(Publication {
            changed: Condvar::new(),
            active: Mutex::new(ActiveState {
                revision: format!("{run_id}-0"),
                ..ActiveState::default()
            }),
        });
        let worker_state = Arc::clone(&state);
        let worker = thread::spawn(move || serve_loop(listener, port, worker_state, stop));

        Ok(Self {
            app,
            run_id,
            run_root,
            port,
            generation: 0,
            retained: Vec::new(),
            session: Default::default(),
            state,
            worker: Some((wake, worker)),
        })
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    #[cfg(test)]
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn rebuilds(&self) -> u64 {
        self.generation
    }

    pub fn rebuild(&mut self) -> BuildOutcome {
        self.generation += 1;
        let gen = self.generation;
        let revision = format!("{}-{gen}", self.run_id);
        let out = self.run_root.join(format!("gen-{gen}"));
        let (envelope, source_paths) = self.session.build_observed(&exact_static_web::Build {
            app: self.app.clone(),
            out: out.clone(),
            development: true,
            fragment: None,
        });
        let passed = envelope.verdict == Verdict::Pass;
        let mut warnings: Vec<_> = envelope.findings.iter().map(exact_diag::render).collect();
        let mut summary = envelope.text;
        let mut next = ActiveState {
            revision: revision.clone(),
            ..ActiveState::default()
        };
        if passed {
            next.routes = read_routes(&out).into();
            next.dir = Some(out.clone());
            self.retained.push(out);
        } else {
            let _ = fs::remove_dir_all(&out);
            if !warnings.is_empty() {
                summary = warnings.join("\n\n");
                warnings.clear();
            }
            next.error_html = Some(render_error_page(&summary).into());
        }
        *self.state.active.lock().unwrap() = next;
        self.state.changed.notify_all();
        while self.retained.len() > 2 {
            let _ = fs::remove_dir_all(self.retained.remove(0));
        }
        BuildOutcome {
            source_paths,
            passed,
            revision,
            summary,
            warnings,
        }
    }

    pub fn shutdown(&mut self) {
        if let Some((wake, worker)) = self.worker.take() {
            // Closing the write end wakes poll.
            drop(wake);
            let _ = worker.join();
        }
    }
}

impl Drop for DevServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn bind_range(from: u16, to: u16) -> Result<TcpListener, String> {
    let mut last = None;
    for port in from..=to {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(listener) => return Ok(listener),
            Err(err) => last = Some(err),
        }
    }
    Err(format!(
        "no free loopback port in {from}..={to}: {}",
        last.map_or_else(|| "unavailable".into(), |e| e.to_string())
    ))
}

fn prune_stale_runs(web_root: &Path) {
    let Ok(entries) = fs::read_dir(web_root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(rest) = name.strip_prefix("run-") else {
            continue;
        };
        let Some(pid_str) = rest.split('-').next() else {
            continue;
        };
        if let Ok(pid) = pid_str.parse::<u32>() {
            if pid != std::process::id() && !pid_alive(pid) {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
}

fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        std::process::Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

fn read_routes(dir: &Path) -> Vec<RouteRow> {
    let Ok(text) = fs::read_to_string(dir.join("routes.json")) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    match value {
        serde_json::Value::Array(items) => items
            .into_iter()
            .filter_map(|item| serde_json::from_value::<RouteRow>(item).ok())
            .filter(|row| row.document.is_some() || row.redirect.is_some())
            .collect(),
        serde_json::Value::Object(map) => map
            .into_iter()
            .filter_map(|(pattern, doc)| {
                Some(RouteRow {
                    pattern,
                    document: Some(doc.as_str()?.to_string()),
                    param_map: String::new(),
                    status: None,
                    redirect: None,
                })
            })
            .collect(),
        _ => Vec::new(),
    }
}

struct ConnectionGuard(Arc<AtomicUsize>);

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn try_acquire_slot(active: &Arc<AtomicUsize>) -> Option<ConnectionGuard> {
    active
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n < MAX_CONNECTIONS).then_some(n + 1)
        })
        .ok()?;
    Some(ConnectionGuard(Arc::clone(active)))
}

fn serve_loop(listener: TcpListener, port: u16, state: Arc<Publication>, stop: Stop) {
    let active = Arc::new(AtomicUsize::new(0));
    let mut fds = [
        PollFd::new(&listener, PollFlags::IN),
        PollFd::new(&stop, PollFlags::IN),
    ];
    while rustix::io::retry_on_intr(|| poll(&mut fds, None)).is_ok() {
        if !fds[1].revents().is_empty() {
            break;
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let Some(guard) = try_acquire_slot(&active) else {
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                    write_response(
                        &mut stream,
                        503,
                        "Service Unavailable",
                        "text/plain; charset=utf-8",
                        b"Too many concurrent connections",
                        None,
                        false,
                    );
                    continue;
                };
                let state = Arc::clone(&state);
                let _ = thread::Builder::new().spawn(move || {
                    let _guard = guard;
                    handle_connection(stream, port, &state);
                });
            }
            Err(_) => thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn allowed_host(port: u16, host: &str) -> bool {
    let allowed = [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
    ];
    if allowed.iter().any(|ok| host.eq_ignore_ascii_case(ok)) {
        return true;
    }
    port == 80
        && ["127.0.0.1", "localhost", "[::1]"]
            .iter()
            .any(|ok| host.eq_ignore_ascii_case(ok))
}

fn allowed_origin(port: u16, origin: &str) -> bool {
    let Some(rest) = origin
        .get(..7)
        .filter(|s| s.eq_ignore_ascii_case("http://"))
        .map(|_| &origin[7..])
    else {
        return false;
    };
    allowed_host(port, rest)
}

fn is_header_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

fn strip_http_crlf(line: &str) -> Result<&str, (u16, &'static str)> {
    let Some(without_lf) = line.strip_suffix('\n') else {
        return Err((400, "truncated HTTP header line"));
    };
    let trimmed = without_lf.strip_suffix('\r').unwrap_or(without_lf);
    if trimmed.contains('\r') {
        return Err((400, "bare CR in HTTP header line"));
    }
    Ok(trimmed)
}

fn read_bounded_line(
    reader: &mut BufReader<&TcpStream>,
    max_bytes: usize,
    deadline: Instant,
) -> Result<String, (u16, &'static str)> {
    let mut buf = Vec::new();
    let limit = max_bytes.saturating_add(1);
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err((408, "request timed out"));
        };
        if remaining.is_zero() {
            return Err((408, "request timed out"));
        }
        let _ = reader.get_ref().set_read_timeout(Some(remaining));
        let avail = match reader.fill_buf() {
            Ok([]) => return Err((400, "truncated HTTP header")),
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                return Err((408, "request timed out"));
            }
            Err(_) => return Err((400, "read error")),
        };
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if buf.len() + take > max_bytes {
                reader.consume(take);
                return Err((431, "request header too large"));
            }
            buf.extend_from_slice(&avail[..take]);
            reader.consume(take);
            return String::from_utf8(buf).map_err(|_| (400, "request header must be UTF-8"));
        }
        let take = avail.len().min(limit.saturating_sub(buf.len()));
        buf.extend_from_slice(&avail[..take]);
        reader.consume(take);
        if buf.len() > max_bytes {
            return Err((431, "request header too large"));
        }
    }
}

fn parse_request(
    stream: &TcpStream,
    port: u16,
    deadline: Instant,
) -> Result<(String, String), (u16, &'static str)> {
    let mut reader = BufReader::new(stream);
    let line = read_bounded_line(&mut reader, MAX_HEADER_LINE, deadline)?;
    let mut total_headers = line.len();
    let req_line = strip_http_crlf(&line)?;
    if req_line.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err((400, "control character in request line"));
    }
    let mut parts = req_line.split(' ');
    let Some(method) = parts.next().filter(|m| !m.is_empty()) else {
        return Err((400, "missing HTTP method"));
    };
    let Some(target) = parts.next().filter(|t| !t.is_empty()) else {
        return Err((400, "missing HTTP request target"));
    };
    let Some(version) = parts
        .next()
        .filter(|v| matches!(*v, "HTTP/1.0" | "HTTP/1.1"))
    else {
        return Err((400, "unsupported HTTP version"));
    };
    if parts.next().is_some() || version.is_empty() {
        return Err((400, "malformed HTTP request line"));
    }

    let mut host: Option<String> = None;
    let mut origin: Option<String> = None;
    let mut fetch_site: Option<String> = None;
    let mut headers = 0usize;
    loop {
        let remaining = MAX_HEADER_BYTES.saturating_sub(total_headers);
        let header = read_bounded_line(&mut reader, remaining.min(MAX_HEADER_LINE), deadline)?;
        total_headers += header.len();
        let trimmed = strip_http_crlf(&header)?;
        if trimmed.is_empty() {
            break;
        }
        headers += 1;
        if headers > MAX_HEADERS {
            return Err((431, "too many headers"));
        }
        let Some((k, v)) = trimmed.split_once(':') else {
            return Err((400, "malformed header"));
        };
        if k.is_empty() || !k.bytes().all(is_header_token) {
            return Err((400, "malformed header name"));
        }
        if v.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
            return Err((400, "control character in header value"));
        }
        let val = v.trim_matches([' ', '\t']);
        if k.eq_ignore_ascii_case("host") {
            if host.is_some() {
                return Err((400, "duplicate Host header"));
            }
            host = Some(val.to_string());
        } else if k.eq_ignore_ascii_case("origin") {
            if origin.is_some() {
                return Err((403, "duplicate Origin header"));
            }
            origin = Some(val.to_string());
        } else if k.eq_ignore_ascii_case("sec-fetch-site") {
            if fetch_site.is_some() {
                return Err((403, "duplicate Sec-Fetch-Site header"));
            }
            fetch_site = Some(val.to_string());
        }
    }

    let Some(host) = host else {
        return Err((400, "missing Host header"));
    };
    if !allowed_host(port, &host) {
        return Err((403, "Host must name this loopback dev server"));
    }
    if let Some(origin_val) = origin.as_deref() {
        if !allowed_origin(port, origin_val) {
            return Err((403, "Origin must match this loopback dev server"));
        }
    }
    if let Some(site_val) = fetch_site.as_deref() {
        let ok =
            site_val.eq_ignore_ascii_case("same-origin") || site_val.eq_ignore_ascii_case("none");
        if !ok {
            return Err((403, "cross-site dev server request refused"));
        }
    }
    Ok((method.to_string(), target.to_string()))
}

fn handle_connection(mut stream: TcpStream, port: u16, state: &Publication) {
    let deadline = Instant::now() + IO_TIMEOUT;
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let (method, raw_target) = match parse_request(&stream, port, deadline) {
        Ok(parsed) => parsed,
        Err((status, msg)) => {
            write_response(
                &mut stream,
                status,
                reason_phrase(status),
                "text/plain; charset=utf-8",
                msg.as_bytes(),
                None,
                false,
            );
            return;
        }
    };
    if !matches!(method.as_str(), "GET" | "HEAD") {
        write_response(
            &mut stream,
            405,
            "Method Not Allowed",
            "text/plain; charset=utf-8",
            b"Method Not Allowed",
            None,
            method == "HEAD",
        );
        return;
    }
    let (path, previous) = raw_target.split_once('?').unwrap_or((&raw_target, ""));
    let version = path == "/__exact_dev/version";
    let state = {
        let mut active = state.active.lock().unwrap();
        if version && method == "GET" {
            (active, _) = state
                .changed
                .wait_timeout_while(active, Duration::from_millis(400), |s| {
                    s.revision == previous
                })
                .unwrap();
        }
        active.clone()
    };
    if version {
        write_response(
            &mut stream,
            200,
            "OK",
            "text/plain; charset=utf-8",
            state.revision.as_bytes(),
            None,
            method == "HEAD",
        );
        return;
    }
    if let Some(ref error_html) = state.error_html {
        let body = inject_reload(error_html.as_bytes(), &state.revision);
        write_response(
            &mut stream,
            500,
            "Internal Server Error",
            "text/html; charset=utf-8",
            &body,
            None,
            method == "HEAD",
        );
        return;
    }
    let Some(ref dir) = state.dir else {
        write_response(
            &mut stream,
            503,
            "Service Unavailable",
            "text/plain; charset=utf-8",
            b"Building...",
            None,
            method == "HEAD",
        );
        return;
    };

    match resolve_request(dir, &state.routes, &raw_target) {
        Resolved::Redirect { status, location } => {
            if location.bytes().any(|b| b < 0x20 || b == 0x7f) {
                write_response(
                    &mut stream,
                    500,
                    "Internal Server Error",
                    "text/plain; charset=utf-8",
                    b"Invalid redirect location",
                    None,
                    method == "HEAD",
                );
                return;
            }
            write_response(
                &mut stream,
                status,
                reason_phrase(status),
                "text/plain; charset=utf-8",
                b"",
                Some(&location),
                true,
            );
        }
        Resolved::File {
            status,
            content_type,
            body,
        } => {
            let payload = if content_type.starts_with("text/html") {
                inject_reload(&body, &state.revision)
            } else {
                body
            };
            write_response(
                &mut stream,
                status,
                reason_phrase(status),
                content_type,
                &payload,
                None,
                method == "HEAD",
            );
        }
    }
}

enum Resolved {
    Redirect {
        status: u16,
        location: String,
    },
    File {
        status: u16,
        content_type: &'static str,
        body: Vec<u8>,
    },
}

fn resolve_request(dir: &Path, routes: &[RouteRow], raw_target: &str) -> Resolved {
    let raw_path = raw_target.split('?').next().unwrap_or("/");
    let file = |name: &str, status| {
        read_confined_file(dir, name).map(|(path, body)| Resolved::File {
            status,
            content_type: content_type_for(&path),
            body,
        })
    };
    if let Some(row) = match_route(routes, raw_path) {
        if let Some(target) = &row.redirect {
            if let Some(location) = row.location(raw_target, target) {
                return Resolved::Redirect {
                    status: row.status.unwrap_or(308),
                    location,
                };
            }
        } else if let Some(response) = row
            .document
            .as_ref()
            .and_then(|doc| file(doc, row.status.unwrap_or(200)))
        {
            return response;
        }
    }
    let path = raw_path.trim_start_matches('/');
    let rel = if path.is_empty() { "index.html" } else { path };
    file(rel, 200)
        .or_else(|| file(&format!("{}/index.html", rel.trim_end_matches('/')), 200))
        .or_else(|| file("404.html", 404))
        .unwrap_or_else(|| Resolved::File {
            status: 404,
            content_type: "text/html; charset=utf-8",
            body: b"<!doctype html><html><body><h1>404 Not Found</h1></body></html>".to_vec(),
        })
}

impl RouteRow {
    fn location(&self, raw: &str, target: &str) -> Option<String> {
        // Escaped literal aliases name a document and already have a final URL.
        if self.document.is_some() {
            return Some(target.to_owned());
        }
        let map: Vec<_> = self
            .param_map
            .split(',')
            .filter_map(|p| p.split_once('='))
            .collect();
        let rule = exact_location::Redirect {
            from_pattern: &self.pattern,
            to_route: target,
            param_map: &map,
            status: self.status.unwrap_or(308),
        };
        let (url, status) =
            exact_location::RedirectTable::rewrite(&[rule], raw, |_| Ok(target)).ok()?;
        status.map(|_| url)
    }
}

pub fn match_route<'a>(routes: &'a [RouteRow], path: &str) -> Option<&'a RouteRow> {
    // Exact pattern match before parametric match.
    if let Some(exact) = routes.iter().find(|r| r.pattern == path) {
        return Some(exact);
    }
    fn parts(path: &str) -> impl Iterator<Item = &str> {
        path.split('/').filter(|s| !s.is_empty())
    }
    routes.iter().find(|row| {
        let mut request = parts(path);
        row.pattern.contains(':')
            && parts(&row.pattern)
                .all(|p| request.next().is_some_and(|r| p.starts_with(':') || p == r))
            && request.next().is_none()
    })
}

fn read_confined_file(base: &Path, relative: &str) -> Option<(PathBuf, Vec<u8>)> {
    if relative.contains(['\\', '\0']) {
        return None;
    }
    let canon_base = fs::canonicalize(base).ok()?;
    let mut path = canon_base.clone();
    let mut has_segment = false;
    for comp in Path::new(relative).components() {
        match comp {
            Component::Normal(part) => {
                path.push(part);
                let meta = fs::symlink_metadata(&path).ok()?;
                if meta.file_type().is_symlink() {
                    return None;
                }
                has_segment = true;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if !has_segment {
        return None;
    }
    let canon_target = fs::canonicalize(&path).ok()?;
    if !canon_target.starts_with(&canon_base) {
        return None;
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "x86")))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0o0400000); // O_NOFOLLOW on x86/x86_64 Linux
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0o0100000); // O_NOFOLLOW on aarch64 Linux
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x0100); // O_NOFOLLOW on macOS
    }
    let file = opts.open(&path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_STATIC_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    file.take(MAX_STATIC_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_STATIC_FILE_BYTES {
        return None;
    }
    Some((path, bytes))
}

fn inject_reload(html_bytes: &[u8], revision: &str) -> Vec<u8> {
    let text = String::from_utf8_lossy(html_bytes);
    let (before, after) = text.split_at(text.rfind("</body>").unwrap_or(text.len()));
    // A rebuild can finish between serving the page and its first poll.
    format!(
        "{before}<script>(async function watch(){{try{{\
         const hidden=document.hidden;\
         const r=await fetch(hidden?'/__exact_dev/version':'/__exact_dev/version?{revision}',{{cache:'no-store'}});\
         if(r.ok && await r.text() !== '{revision}') return location.reload();\
         if(r.ok && !hidden) return void watch()\
         }}catch{{}}setTimeout(watch,400)}})()</script>{after}"
    )
    .into_bytes()
}

fn render_error_page(diagnostics: &str) -> String {
    let escaped = diagnostics
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Build failed</title>\
         <style>body{{font-family:ui-monospace,monospace;padding:24px;background:#161618;color:#f5f5f7}}\
         h1{{color:#ff6961;font-size:18px}}pre{{white-space:pre-wrap;line-height:1.45}}</style></head>\
         <body><h1>Exact dev: build failed</h1><pre>{escaped}</pre></body></html>"
    )
}

fn content_type_for(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("wasm") => "application/wasm",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        _ => "application/octet-stream",
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        301 => "Moved Permanently",
        302 => "Found",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "OK",
    }
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
    location: Option<&str>,
    head_only: bool,
) {
    let mut header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(loc) = location {
        if !loc.bytes().any(|b| b < 0x20 || b == 0x7f) {
            header.push_str(&format!("Location: {loc}\r\n"));
        }
    }
    header.push_str("\r\n");
    let _ = stream.write_all(header.as_bytes());
    if !head_only {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}
