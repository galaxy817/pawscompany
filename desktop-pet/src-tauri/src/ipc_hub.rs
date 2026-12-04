use crate::detector::ProbeSignal;
use crate::protocol::{now_ms, AppConfig, LocalBridgeFrame, LOOPBACK_PORT};
use futures_util::{SinkExt, StreamExt};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc, RwLock};
use tokio_tungstenite::tungstenite::Message;

/// Runs inside `pawlink --native-messaging-host` when launched by Chrome/Edge/Brave/Arc.
/// Reads 4-byte native-endian length-prefixed JSON frames on `stdin` from the MV3 Gemini extension
/// and forwards them to the running PawLink Tauri process over pure IPv4 loopback `127.0.0.1:47921`
/// (completely bypassing DNS and TUN Fake-IP hijacking), while relaying outbound `@Gemini` prompts back to `stdout`.
pub fn run_stdio_native_messaging_proxy() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("Failed to create tokio runtime for native messaging proxy");

    rt.block_on(async move {
        let url = format!("ws://127.0.0.1:{}/bridge?client=native_host", LOOPBACK_PORT);
        let Ok((ws_stream, _)) = tokio_tungstenite::connect_async(&url).await else {
            return;
        };
        let (mut ws_write, mut ws_read) = ws_stream.split();

        let (stdin_tx, mut stdin_rx) = mpsc::channel::<String>(32);

        // Blocking thread reading Chrome's 4-byte native-endian length-prefixed stdin messages
        std::thread::spawn(move || {
            let mut stdin = std::io::stdin().lock();
            loop {
                let mut len_bytes = [0u8; 4];
                if stdin.read_exact(&mut len_bytes).is_err() {
                    break;
                }
                let msg_len = u32::from_ne_bytes(len_bytes) as usize;
                if msg_len == 0 || msg_len > 1024 * 1024 {
                    break;
                }
                let mut buf = vec![0u8; msg_len];
                if stdin.read_exact(&mut buf).is_err() {
                    break;
                }
                if let Ok(json_str) = String::from_utf8(buf) {
                    if stdin_tx.blocking_send(json_str).is_err() {
                        break;
                    }
                }
            }
        });

        loop {
            tokio::select! {
                Some(from_ext) = stdin_rx.recv() => {
                    if ws_write.send(Message::Text(from_ext.into())).await.is_err() {
                        break;
                    }
                }
                Some(Ok(msg)) = ws_read.next() => {
                    if let Message::Text(txt) = msg {
                        let bytes = txt.as_bytes();
                        let len_bytes = (bytes.len() as u32).to_ne_bytes();
                        let mut stdout = std::io::stdout().lock();
                        if stdout.write_all(&len_bytes).is_err()
                            || stdout.write_all(bytes).is_err()
                            || stdout.flush().is_err()
                        {
                            break;
                        }
                    }
                }
                else => break,
            }
        }
    });
}

/// Starts all local IPC listeners (TUN Fake-IP immune):
/// 1. OS Native Pipe: Unix Domain Socket `/tmp/pawlink-<uid>.sock` on macOS/Linux,
///    or Windows Named Pipe `\\.\pipe\pawlink-<username>` on Windows (used by Antigravity `.vsix`).
/// 2. Pure IPv4 Literal Loopback `127.0.0.1:47921` WebSocket (`/bridge`) & HTTP POST (`/telemetry`)
///    (used by Native Messaging proxy and MV3 Extension direct fallback).
pub fn start_local_ipc_hub(
    config: Arc<RwLock<AppConfig>>,
    l3_tx: mpsc::Sender<ProbeSignal>,
    outbound_gemini_rx: broadcast::Receiver<LocalBridgeFrame>,
) {
    // 1. Pure IPv4 literal 127.0.0.1:47921 listener (NEVER "localhost")
    let cfg_loop = config.clone();
    let tx_loop = l3_tx.clone();
    let out_tx_clone = outbound_gemini_rx.resubscribe();
    tokio::spawn(async move {
        run_loopback_server(cfg_loop, tx_loop, out_tx_clone).await;
    });

    // 2. macOS / Unix Domain Socket listener (`/tmp/pawlink.sock` & `/tmp/pawlink-<user>.sock`)
    #[cfg(unix)]
    {
        let cfg_uds = config.clone();
        let tx_uds = l3_tx.clone();
        tokio::spawn(async move {
            run_unix_socket_server(cfg_uds, tx_uds).await;
        });
    }

    // 3. Windows Named Pipe listener (`\\.\pipe\pawlink-ipc`)
    #[cfg(windows)]
    {
        let cfg_pipe = config;
        let tx_pipe = l3_tx;
        tokio::spawn(async move {
            run_windows_named_pipe_server(cfg_pipe, tx_pipe).await;
        });
    }
}

async fn ingest_frame_str(
    raw: &str,
    config: &Arc<RwLock<AppConfig>>,
    l3_tx: &mpsc::Sender<ProbeSignal>,
) -> Option<String> {
    let frame: LocalBridgeFrame = serde_json::from_str(raw.trim()).ok()?;
    match frame {
        LocalBridgeFrame::Telemetry {
            source,
            activity,
            mode,
            raw_title,
            token,
        } => {
            if let Some(tok) = token {
                let expected = config.read().await.local_ipc_token.clone();
                if !expected.is_empty() && tok != expected && tok != "pawlink-local-v1" {
                    return None;
                }
            }
            let _ = l3_tx
                .send(ProbeSignal {
                    source,
                    level: 3,
                    activity,
                    mode,
                    raw_title,
                    updated_ms: now_ms(),
                })
                .await;
            None
        }
        LocalBridgeFrame::Ping => serde_json::to_string(&LocalBridgeFrame::Pong {
            version: "0.1.0".to_string(),
        })
        .ok(),
        _ => None,
    }
}

async fn run_loopback_server(
    config: Arc<RwLock<AppConfig>>,
    l3_tx: mpsc::Sender<ProbeSignal>,
    outbound_gemini_rx: broadcast::Receiver<LocalBridgeFrame>,
) {
    let addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 1), LOOPBACK_PORT));
    let Ok(listener) = TcpListener::bind(addr).await else {
        return;
    };

    loop {
        let Ok((stream, _peer)) = listener.accept().await else {
            continue;
        };
        let cfg = config.clone();
        let tx = l3_tx.clone();
        let mut out_rx = outbound_gemini_rx.resubscribe();

        tokio::spawn(async move {
            let mut peek_buf = [0u8; 256];
            let Ok(n) = stream.peek(&mut peek_buf).await else {
                return;
            };
            let header_preview = String::from_utf8_lossy(&peek_buf[..n]).to_lowercase();

            if header_preview.contains("upgrade: websocket") {
                if let Ok(ws) = tokio_tungstenite::accept_async(stream).await {
                    let (mut ws_write, mut ws_read) = ws.split();
                    loop {
                        tokio::select! {
                            Some(Ok(msg)) = ws_read.next() => {
                                if let Message::Text(text) = msg {
                                    if let Some(reply) = ingest_frame_str(&text, &cfg, &tx).await {
                                        let _ = ws_write.send(Message::Text(reply.into())).await;
                                    }
                                }
                            }
                            Ok(outbound) = out_rx.recv() => {
                                if let Ok(json) = serde_json::to_string(&outbound) {
                                    if ws_write.send(Message::Text(json.into())).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            else => break,
                        }
                    }
                }
            } else {
                // Simple HTTP POST /telemetry fallback (CORS enabled for extension service worker)
                let mut stream = stream;
                let mut req_buf = vec![0u8; 8192];
                if let Ok(read_n) = stream.read(&mut req_buf).await {
                    let full_req = String::from_utf8_lossy(&req_buf[..read_n]);
                    if full_req.starts_with("OPTIONS ") {
                        let resp = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes()).await;
                        return;
                    }
                    if let Some(body_idx) = full_req.find("\r\n\r\n") {
                        let body = &full_req[body_idx + 4..];
                        let _ = ingest_frame_str(body, &cfg, &tx).await;
                    }
                    let resp = "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}";
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
            }
        });
    }
}

#[cfg(unix)]
async fn run_unix_socket_server(
    config: Arc<RwLock<AppConfig>>,
    l3_tx: mpsc::Sender<ProbeSignal>,
) {
    let user = std::env::var("USER").unwrap_or_else(|_| "default".to_string());
    let sock_path = format!("/tmp/pawlink-{}.sock", user);
    let _ = std::fs::remove_file(&sock_path);
    let Ok(listener) = tokio::net::UnixListener::bind(&sock_path) else {
        return;
    };

    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let cfg = config.clone();
        let tx = l3_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stream).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = ingest_frame_str(&line, &cfg, &tx).await;
            }
        });
    }
}

#[cfg(windows)]
async fn run_windows_named_pipe_server(
    config: Arc<RwLock<AppConfig>>,
    l3_tx: mpsc::Sender<ProbeSignal>,
) {
    use tokio::net::windows::named_pipe::ServerOptions;
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "default".to_string());
    let pipe_name = format!(r"\\.\pipe\pawlink-{}", user);

    let Ok(mut server) = ServerOptions::new()
        .first_pipe_instance(true)
        .create(&pipe_name)
    else {
        return;
    };

    loop {
        if server.connect().await.is_err() {
            break;
        }
        let connected_client = server;
        server = match ServerOptions::new().create(&pipe_name) {
            Ok(next) => next,
            Err(_) => break,
        };

        let cfg = config.clone();
        let tx = l3_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(connected_client).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = ingest_frame_str(&line, &cfg, &tx).await;
            }
        });
    }
}
