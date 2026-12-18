//! End-to-end tests for in-process `tui.serve` + `tui.upgradeWebSocket` (`LLP 0019.002`).
//!
//! Verifies:
//! 1. Ephemeral `port: 0` bind + `onListen` + synchronous `EADDRINUSE` refusal.
//! 2. HTTP GET + `async` POST `Request -> Response` round-trips.
//! 3. Default `Host` and WebSocket `Origin` rejection (`403 Forbidden`) + `allowedOrigins` pass.
//! 4. Deferred `101` activation: calling `upgradeWebSocket(req)` then returning `403` never leaks.
//! 5. Live WebSocket text echo + `ingressPolicy: "latest-binary"` binary delivery into `SurfaceStore`.
//! 6. Clean `server.stop()` releasing the port immediately.

#![cfg(feature = "net")]

use exact_terminal::{Host, Mode, Vt};
use exact_tui_stub::{TsWorkerBridge, WorkerConfig, wait_for_async_settle};
use ibex_compile::{CompileOptions, compile_source};
use ibex_standalone::vfs::EmbeddedVfs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn raw_http_exchange(port: u16, req_raw: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect loopback");
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    s.write_all(req_raw.as_bytes()).unwrap();
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

fn send_masked_ws_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8]) {
    let mut frame = Vec::with_capacity(14 + payload.len());
    frame.push(0x80 | opcode); // FIN + opcode
    let mask_key = [0x12u8, 0x34, 0x56, 0x78];
    if payload.len() < 126 {
        frame.push(0x80 | (payload.len() as u8));
    } else {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    }
    frame.extend_from_slice(&mask_key);
    for (i, &b) in payload.iter().enumerate() {
        frame.push(b ^ mask_key[i & 3]);
    }
    stream.write_all(&frame).unwrap();
}

fn read_unmasked_ws_frame(stream: &mut TcpStream) -> (u8, Vec<u8>) {
    let mut hdr = [0u8; 2];
    stream.read_exact(&mut hdr).unwrap();
    let opcode = hdr[0] & 0x0f;
    let mut len = (hdr[1] & 0x7f) as usize;
    if len == 126 {
        let mut ext = [0u8; 2];
        stream.read_exact(&mut ext).unwrap();
        len = u16::from_be_bytes(ext) as usize;
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).unwrap();
    (opcode, payload)
}

#[test]
fn tui_serve_http_security_deferred_upgrade_and_latest_binary_ws() {
    let contract_src = r#"
type Info = {
  port: number,
  textMsgs: number,
  binMsgs: number,
  lastBin: number,
  bindErr: bool,
}

component App:
  resource info = getInfo() as shape Info
  view:
    column width="100%" height="100%":
      text `port=${info.port} text=${info.textMsgs} bin=${info.binMsgs} last=${info.lastBin} err=${info.bindErr}`
"#;

    let tmp_contract = std::env::temp_dir().join(format!(
        "exact-tui-serve-it-{}.contract",
        std::process::id()
    ));
    std::fs::write(&tmp_contract, contract_src).expect("write temp contract");
    let plan = contract::compile_path_terminal(&tmp_contract)
        .unwrap_or_else(|e| panic!("compile contract failed: {e:?}"));
    let _ = std::fs::remove_file(&tmp_contract);

    let js_src = r#"
let boundPort = 0;
let textMsgs = 0;
let binMsgs = 0;
let lastBin = 0;
let bindErr = false;

const srv = tui.serve(
  {
    hostname: "127.0.0.1",
    port: 0,
    allowedOrigins: ["https://allowed.example:8443"],
    onListen(info) {
      boundPort = info.port;
      tui.invalidate("getInfo");
    },
  },
  async (req) => {
    const url = new URL(req.url);
    if (url.pathname === "/ping") {
      return new Response("pong", { headers: { "x-ok": "yes" } });
    }
    if (url.pathname === "/echo" && req.method === "POST") {
      const body = await req.text();
      return new Response("echo:" + body, { status: 201 });
    }
    if (url.pathname === "/ws-abort") {
      // Call upgradeWebSocket, then intentionally return 403 -> must NOT send 101 or leak.
      const { response } = tui.upgradeWebSocket(req);
      void response;
      return new Response("denied", { status: 403 });
    }
    if (url.pathname === "/ws") {
      const { socket, response } = tui.upgradeWebSocket(req, {
        ingressPolicy: "latest-binary",
        maxPayloadLength: 65536,
      });
      socket.onopen = () => {
        socket.send("welcome");
      };
      socket.onmessage = (ev) => {
        if (typeof ev.data === "string") {
          textMsgs++;
          socket.send("got:" + ev.data);
          tui.invalidate("getInfo");
        } else {
          binMsgs++;
          lastBin = ev.data.length > 0 ? ev.data[0] : -1;
          socket.send(new Uint8Array([lastBin]));
          tui.invalidate("getInfo");
        }
      };
      return response;
    }
    return new Response("not-found", { status: 404 });
  },
);

// Verify EADDRINUSE throws synchronously when re-binding the exact same port.
try {
  tui.serve({ hostname: "127.0.0.1", port: srv.port }, () => new Response("dup"));
} catch (_e) {
  bindErr = true;
}

export function getInfo() {
  return { port: boundPort || srv.port, textMsgs, binMsgs, lastBin, bindErr };
}
"#;

    let ibc_bytes = compile_source(
        js_src,
        &CompileOptions {
            filename: "serve_test.js".into(),
            return_module_namespace: true,
            ..CompileOptions::default()
        },
    )
    .expect("compile serve_test.js");

    let bridge = TsWorkerBridge::spawn(WorkerConfig {
        plan: plan.clone(),
        ibc_bytes,
        is_snapshot: false,
        vfs: EmbeddedVfs::new(),
        argv: vec!["serve_test".into()],
        web_fetch: true,
        lockdown: true,
        allow_piped_stdin: false,
        hot_reload_enabled: false,
        aot: None,
    })
    .expect("spawn TsWorkerBridge");

    let mut host = Host::boot(plan, "/", bridge, (), Mode::Fullscreen, 80, 10).expect("boot");
    let mut vt = Vt::new(&host);
    wait_for_async_settle(&mut host, Duration::from_secs(3)).expect("initial settle");
    vt.render(&mut host);

    let screen = vt.text(false);
    let port: u16 = screen
        .split("port=")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("missing bound port in screen:\n{screen}"));
    assert!(port > 0, "port was 0 in screen:\n{screen}");
    assert!(
        screen.contains("err=true"),
        "expected EADDRINUSE refusal on duplicate bind:\n{screen}"
    );

    // 1. Standard GET /ping with valid Host
    let resp = raw_http_exchange(
        port,
        &format!("GET /ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"),
    );
    assert!(
        resp.starts_with("HTTP/1.1 200 OK"),
        "unexpected GET resp: {resp}"
    );
    assert!(
        resp.to_ascii_lowercase().contains("x-ok: yes"),
        "missing header: {resp}"
    );
    assert!(resp.ends_with("pong"), "unexpected GET body: {resp}");

    // 2. Async POST /echo
    let resp_post = raw_http_exchange(
        port,
        &format!(
            "POST /echo HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"
        ),
    );
    assert!(
        resp_post.starts_with("HTTP/1.1 201"),
        "unexpected POST resp: {resp_post}"
    );
    assert!(
        resp_post.ends_with("echo:hello"),
        "unexpected POST body: {resp_post}"
    );

    // 3. Evil Host header must be rejected with 403 (DNS rebinding protection)
    let resp_evil_host = raw_http_exchange(
        port,
        "GET /ping HTTP/1.1\r\nHost: evil.attacker.example\r\nConnection: close\r\n\r\n",
    );
    assert!(
        resp_evil_host.starts_with("HTTP/1.1 403"),
        "expected 403 for bad Host, got: {resp_evil_host}"
    );

    // 4. Evil browser WebSocket Origin must be rejected with 403 (CSWSH protection)
    let resp_evil_origin = raw_http_exchange(
        port,
        &format!(
            "GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: https://evil.example\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        ),
    );
    assert!(
        resp_evil_origin.starts_with("HTTP/1.1 403"),
        "expected 403 for bad Origin, got: {resp_evil_origin}"
    );

    // 5. Deferred upgrade abort: handler called upgradeWebSocket() then returned 403 -> must get 403!
    let resp_abort = raw_http_exchange(
        port,
        &format!(
            "GET /ws-abort HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: https://allowed.example:8443\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nConnection: close\r\n\r\n"
        ),
    );
    assert!(
        resp_abort.starts_with("HTTP/1.1 403"),
        "expected 403 on aborted upgrade, got: {resp_abort}"
    );
    assert!(resp_abort.ends_with("denied"));

    // 6. Valid WebSocket upgrade with allowedOrigins + text + binary round-trip!
    let mut ws = TcpStream::connect(("127.0.0.1", port)).expect("connect ws");
    ws.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let req = format!(
        "GET /ws HTTP/1.1\r\nHost: allowed.example:8443\r\nOrigin: https://allowed.example:8443\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    ws.write_all(req.as_bytes()).unwrap();
    let mut hdr_buf = Vec::new();
    let mut byte = [0u8; 1];
    while !hdr_buf.ends_with(b"\r\n\r\n") {
        ws.read_exact(&mut byte).unwrap();
        hdr_buf.push(byte[0]);
    }
    let hdr_str = String::from_utf8_lossy(&hdr_buf);
    assert!(
        hdr_str.starts_with("HTTP/1.1 101"),
        "expected 101 Switching Protocols, got: {hdr_str}"
    );
    assert!(
        hdr_str.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
        "bad RFC 6455 Sec-WebSocket-Accept: {hdr_str}"
    );

    // Server sends "welcome" in onopen
    let (op0, p0) = read_unmasked_ws_frame(&mut ws);
    assert_eq!(op0, 1);
    assert_eq!(String::from_utf8_lossy(&p0), "welcome");

    // Text echo
    send_masked_ws_frame(&mut ws, 1, b"hi-tui");
    let (op1, p1) = read_unmasked_ws_frame(&mut ws);
    assert_eq!(op1, 1);
    assert_eq!(String::from_utf8_lossy(&p1), "got:hi-tui");

    // Binary frame
    send_masked_ws_frame(&mut ws, 2, &[42, 1, 2, 3]);
    let (op2, p2) = read_unmasked_ws_frame(&mut ws);
    assert_eq!(op2, 2);
    assert_eq!(p2, vec![42]);

    drop(ws);

    // Settle UI and verify JS observed the text + binary messages
    wait_for_async_settle(&mut host, Duration::from_secs(2)).expect("final settle");
    vt.render(&mut host);
    let final_screen = vt.text(false);
    assert!(
        final_screen.contains("text=1 bin=1 last=42"),
        "expected updated counters in UI:\n{final_screen}"
    );

    // Dropping host shuts down worker & releases listener port cleanly!
    drop(host);
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        std::net::TcpListener::bind(("127.0.0.1", port)).is_ok(),
        "expected port {port} to be released cleanly after shutdown"
    );
}

#[test]
fn ibex_serve_streaming_text_decoder_stream_keep_alive_and_unicode_di() {
    let contract_src = r#"
type CompatReport = {
  status: string,
  sseText: string,
  pooledCount: number,
  diStrip: string,
}

component App:
  resource report = getReport() as shape CompatReport

  view:
    column width="100%" height="100%":
      text `status=${report.status} sse=${report.sseText} pooled=${report.pooledCount} di=${report.diStrip}`
"#;

    let tmp_contract = std::env::temp_dir().join(format!(
        "exact-tui-compat-it-{}.contract",
        std::process::id()
    ));
    std::fs::write(&tmp_contract, contract_src).expect("write temp contract");
    let plan = contract::compile_path_terminal(&tmp_contract)
        .unwrap_or_else(|e| panic!("compile contract failed: {e:?}"));
    let _ = std::fs::remove_file(&tmp_contract);

    // Reserve the same exact peer for both directions until the worker is ready to bind.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let peer = listener.local_addr().unwrap();
    let mut grants = vec![
        format!("--allow-listen={peer}"),
        format!("--allow-connect={peer}"),
    ];
    ibex_standalone::capabilities::Launch::parse(&mut grants)
        .unwrap()
        .activate(None)
        .unwrap();
    let policy = ibex_standalone::capabilities::current().expect("restricted test policy");
    let js_src = r#"
let report = { status: "init", sseText: "", pooledCount: 0, diStrip: "" };
let ran = false;

async function runCompat() {
  const srv = Ibex.serve({
    port: TEST_PORT,
    hostname: "127.0.0.1",
    async fetch(req) {
      const url = new URL(req.url);
      if (url.pathname === "/sse") {
        const enc = new TextEncoder();
        const chunks = [
          enc.encode("data: tok-"),
          new Uint8Array([0xc3, 0xa9]),
          enc.encode("\n\ndata: end\n\n"),
        ];
        let i = 0;
        return new Response(
          new ReadableStream({
            pull(c) {
              if (i >= chunks.length) {
                c.close();
                return;
              }
              c.enqueue(chunks[i++]);
            },
          }),
          { headers: { "content-type": "text/event-stream" } },
        );
      }
      if (url.pathname === "/ping") {
        return new Response("ok");
      }
      return new Response("missing", { status: 404 });
    },
  });

  try {
    // 1. Streaming fetch piped through WHATWG TextDecoderStream.
    const resp = await fetch(srv.url + "sse");
    const reader = resp.body.pipeThrough(new TextDecoderStream()).getReader();
    let full = "";
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      full += value;
    }
    report.sseText = full.includes("tok-\u00e9") && full.includes("data: end") ? "ok" : "bad";

    // 2. Repeated keep-alive fetches to the same origin.
    let okCount = 0;
    for (let i = 0; i < 4; i++) {
      const r = await fetch(srv.url + "ping");
      if ((await r.text()) === "ok") okCount++;
    }
    report.pooledCount = okCount;

    // 3. ES2024 RegExp Default_Ignorable_Code_Point property escape.
    report.diStrip = "a\u200bb\ufeffc".replace(/\p{Default_Ignorable_Code_Point}/gu, "");
    report.status = "done";
  } finally {
    await srv.stop(true);
  }
}

export async function getReport() {
  if (!ran) {
    ran = true;
    try { await runCompat(); } catch (e) { report.status = String(e); }
  }
  return report;
}
"#
    .replace("TEST_PORT", &peer.port().to_string());

    let ibc_bytes = compile_source(
        &js_src,
        &CompileOptions {
            filename: "compat_test.js".into(),
            return_module_namespace: true,
            ..CompileOptions::default()
        },
    )
    .expect("compile compat_test.js");

    drop(listener);
    let bridge = TsWorkerBridge::spawn_with_policy(
        WorkerConfig {
            plan: plan.clone(),
            ibc_bytes,
            is_snapshot: false,
            vfs: EmbeddedVfs::new(),
            argv: vec!["compat_test".into()],
            web_fetch: true,
            lockdown: true,
            allow_piped_stdin: false,
            hot_reload_enabled: false,
            aot: None,
        },
        policy,
    )
    .expect("spawn TsWorkerBridge");

    let mut host = Host::boot(plan, "/", bridge, (), Mode::Fullscreen, 80, 10).expect("boot");
    let mut vt = Vt::new(&host);
    wait_for_async_settle(&mut host, Duration::from_secs(5)).expect("compat settle");
    vt.render(&mut host);

    let screen = vt.text(false);
    assert!(
        screen.contains("status=done sse=ok pooled=4 di=abc"),
        "expected compat report on screen:\n{screen}"
    );
}
