use crate::protocol::{
    now_ms, AppConfig, PresencePayload, RelayMode, WorkStatePayload, WssEnvelope,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, Notify, RwLock};
use tokio::time::{sleep, timeout, Duration};
use tokio_tungstenite::tungstenite::Message;

/// Queries the OS routing table's chosen source IPv4 address for both domestic (`223.5.5.5:443`)
/// and overseas (`1.1.1.1:443`) destinations WITHOUT sending a single UDP packet on the wire.
/// Whenever the user toggles TUN VPN, switches proxy nodes, or flips Wi-Fi <-> Mobile Hotspot,
/// this fingerprint changes immediately (within 1s) so we kill half-open TCP sockets right away!
fn probe_route_fingerprint() -> String {
    let route_for = |target: &str| -> String {
        UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| {
                s.connect(target)?;
                s.local_addr()
            })
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|_| "none".to_string())
    };
    format!("{}|{}", route_for("223.5.5.5:443"), route_for("1.1.1.1:443"))
}

pub fn spawn_wss_relay_engine(
    app: AppHandle,
    config: Arc<RwLock<AppConfig>>,
    latest_work: Arc<RwLock<WorkStatePayload>>,
    mut outbound_rx: mpsc::Receiver<(String, serde_json::Value)>,
    config_changed: Arc<Notify>,
) {
    let route_changed = Arc::new(Notify::new());
    let route_notify_bg = route_changed.clone();

    // Sub-second network route / TUN virtual NIC change watcher
    tokio::spawn(async move {
        let mut prev_fp = probe_route_fingerprint();
        loop {
            sleep(Duration::from_millis(900)).await;
            let cur_fp = probe_route_fingerprint();
            if cur_fp != prev_fp {
                prev_fp = cur_fp;
                // Wait 120ms for TUN interface DNS/routes to settle, then trigger instant reconnect
                sleep(Duration::from_millis(120)).await;
                route_notify_bg.notify_one();
            }
        }
    });

    tokio::spawn(async move {
        let seq_counter = AtomicU64::new(1);
        let backoffs_ms = [200u64, 450, 900, 1800, 3500];
        let mut attempt: usize = 0;

        loop {
            let cfg = config.read().await.clone();
            let target = build_wss_endpoint(&cfg);

            let Some((wss_url, is_supabase)) = target else {
                let _ = app.emit("relay-status", json!({ "state": "unconfigured" }));
                tokio::select! {
                    _ = config_changed.notified() => {},
                    _ = sleep(Duration::from_secs(3)) => {},
                }
                continue;
            };

            let connect_res = timeout(
                Duration::from_secs(6),
                tokio_tungstenite::connect_async(&wss_url),
            )
            .await;

            let Ok(Ok((ws_stream, _))) = connect_res else {
                attempt = (attempt + 1).min(backoffs_ms.len() - 1);
                let jitter = (rand::random::<u8>() as u64) % 120;
                let wait_ms = backoffs_ms[attempt] + jitter;
                let _ = app.emit("relay-status", json!({ "state": "reconnecting" }));
                tokio::select! {
                    _ = config_changed.notified() => { attempt = 0; },
                    _ = route_changed.notified() => { attempt = 0; },
                    _ = sleep(Duration::from_millis(wait_ms)) => {},
                }
                continue;
            };

            // Connected! Reset backoff counter
            attempt = 0;
            let _ = app.emit("relay-status", json!({ "state": "connected" }));
            let (mut ws_write, mut ws_read) = ws_stream.split();
            let topic = format!("realtime:pawlink-{}", cfg.room_code);

            // If Supabase Realtime Phoenix protocol v1.0.0: send phx_join
            if is_supabase {
                let join_msg = json!({
                    "topic": topic,
                    "event": "phx_join",
                    "payload": {
                        "config": {
                            "broadcast": { "ack": false, "self": false },
                            "presence": { "key": cfg.sender_id }
                        }
                    },
                    "ref": "1",
                    "join_ref": "1"
                });
                if ws_write
                    .send(Message::Text(join_msg.to_string().into()))
                    .await
                    .is_err()
                {
                    continue;
                }
            }

            // Immediately push current presence + latest work snapshot so peer syncs within <300ms
            let snap = latest_work.read().await.clone();
            let presence_env = WssEnvelope::new(
                &cfg.room_code,
                seq_counter.fetch_add(1, Ordering::Relaxed),
                &cfg.sender_id,
                "presence.ping",
                serde_json::to_value(PresencePayload {
                    status: "online".to_string(),
                    active_source: snap.source,
                    os: std::env::consts::OS.to_string(),
                    nickname: cfg.nickname.clone(),
                    skin: cfg.skin.clone(),
                })
                .unwrap_or_default(),
            );
            let work_env = WssEnvelope::new(
                &cfg.room_code,
                seq_counter.fetch_add(1, Ordering::Relaxed),
                &cfg.sender_id,
                "work.state",
                serde_json::to_value(&snap).unwrap_or_default(),
            );
            let _ = send_envelope(&mut ws_write, is_supabase, &topic, &presence_env).await;
            let _ = send_envelope(&mut ws_write, is_supabase, &topic, &work_env).await;

            let mut heartbeat_tick = tokio::time::interval(Duration::from_secs(12));
            heartbeat_tick.tick().await; // consume initial immediate tick
            let mut last_pong_ms = now_ms();
            let mut awaiting_pong = false;

            loop {
                tokio::select! {
                    _ = config_changed.notified() => {
                        let _ = ws_write.close().await;
                        break;
                    }
                    _ = route_changed.notified() => {
                        // VPN TUN toggled or hotspot switched: drop stale socket immediately
                        break;
                    }
                    _ = heartbeat_tick.tick() => {
                        if awaiting_pong && now_ms().saturating_sub(last_pong_ms) > 15_500 {
                            // Dead half-open TCP socket detected
                            break;
                        }
                        awaiting_pong = true;
                        if is_supabase {
                            let phx_hb = json!({
                                "topic": "phoenix",
                                "event": "heartbeat",
                                "payload": {},
                                "ref": seq_counter.fetch_add(1, Ordering::Relaxed).to_string()
                            });
                            if ws_write.send(Message::Text(phx_hb.to_string().into())).await.is_err() {
                                break;
                            }
                        } else if ws_write.send(Message::Ping(vec![1u8].into())).await.is_err() {
                            break;
                        }

                        // Also broadcast application-level presence heartbeat
                        let cur_cfg = config.read().await.clone();
                        let cur_work = latest_work.read().await.clone();
                        let hb_env = WssEnvelope::new(
                            &cur_cfg.room_code,
                            seq_counter.fetch_add(1, Ordering::Relaxed),
                            &cur_cfg.sender_id,
                            "presence.ping",
                            serde_json::to_value(PresencePayload {
                                status: "online".to_string(),
                                active_source: cur_work.source,
                                os: std::env::consts::OS.to_string(),
                                nickname: cur_cfg.nickname,
                                skin: cur_cfg.skin,
                            }).unwrap_or_default(),
                        );
                        if send_envelope(&mut ws_write, is_supabase, &topic, &hb_env).await.is_err() {
                            break;
                        }
                    }
                    Some((msg_type, payload)) = outbound_rx.recv() => {
                        let cur_cfg = config.read().await.clone();
                        let env = WssEnvelope::new(
                            &cur_cfg.room_code,
                            seq_counter.fetch_add(1, Ordering::Relaxed),
                            &cur_cfg.sender_id,
                            &msg_type,
                            payload,
                        );
                        if send_envelope(&mut ws_write, is_supabase, &topic, &env).await.is_err() {
                            break;
                        }
                    }
                    incoming = ws_read.next() => {
                        match incoming {
                            Some(Ok(Message::Text(txt))) => {
                                last_pong_ms = now_ms();
                                awaiting_pong = false;
                                if let Some(env) = unwrap_incoming_envelope(&txt, is_supabase) {
                                    if env.sender != cfg.sender_id && env.room == cfg.room_code {
                                        // If peer just came online, reply with our current work state snapshot
                                        if env.msg_type == "presence.ping" {
                                            let _ = app.emit("peer-envelope", &env);
                                        } else {
                                            let _ = app.emit("peer-envelope", &env);
                                        }
                                    }
                                }
                            }
                            Some(Ok(Message::Pong(_))) => {
                                last_pong_ms = now_ms();
                                awaiting_pong = false;
                            }
                            Some(Ok(Message::Ping(p))) => {
                                last_pong_ms = now_ms();
                                let _ = ws_write.send(Message::Pong(p)).await;
                            }
                            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                                break;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    });
}

fn build_wss_endpoint(cfg: &AppConfig) -> Option<(String, bool)> {
    match cfg.relay_mode {
        RelayMode::Supabase => {
            let base = cfg.supabase_url.trim().trim_end_matches('/');
            let key = cfg.supabase_anon_key.trim();
            if base.is_empty() || key.is_empty() {
                return None;
            }
            let host = base
                .strip_prefix("https://")
                .or_else(|| base.strip_prefix("http://"))
                .or_else(|| base.strip_prefix("wss://"))
                .unwrap_or(base);
            let url = format!(
                "wss://{}:443/realtime/v1/websocket?apikey={}&vsn=1.0.0",
                host,
                url::form_urlencoded::byte_serialize(key.as_bytes()).collect::<String>()
            );
            Some((url, true))
        }
        RelayMode::CustomWss => {
            let raw = cfg.custom_wss_url.trim();
            if raw.is_empty() {
                return None;
            }
            let sep = if raw.contains('?') { '&' } else { '?' };
            let url = format!(
                "{}{}room={}",
                raw,
                sep,
                url::form_urlencoded::byte_serialize(cfg.room_code.as_bytes()).collect::<String>()
            );
            Some((url, false))
        }
    }
}

async fn send_envelope<S>(
    ws_write: &mut S,
    is_supabase: bool,
    topic: &str,
    env: &WssEnvelope,
) -> Result<(), ()>
where
    S: futures_util::Sink<Message> + Unpin,
{
    let wire = if is_supabase {
        json!({
            "topic": topic,
            "event": "broadcast",
            "payload": {
                "type": "broadcast",
                "event": "pawlink_frame",
                "payload": env
            },
            "ref": env.seq.to_string(),
            "join_ref": "1"
        })
        .to_string()
    } else {
        serde_json::to_string(env).map_err(|_| ())?
    };

    ws_write.send(Message::Text(wire.into())).await.map_err(|_| ())
}

fn unwrap_incoming_envelope(raw: &str, is_supabase: bool) -> Option<WssEnvelope> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    if is_supabase {
        if val.get("event")?.as_str()? == "broadcast" {
            let inner = val.get("payload")?.get("payload")?;
            return serde_json::from_value(inner.clone()).ok();
        }
        None
    } else {
        serde_json::from_value(val).ok()
    }
}
