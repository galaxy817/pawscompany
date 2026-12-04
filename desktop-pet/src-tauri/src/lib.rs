pub mod detector;
pub mod ipc_hub;
pub mod platform;
pub mod protocol;
pub mod wss_relay;

use detector::run_detector_loop;
use ipc_hub::start_local_ipc_hub;
use platform::{
    apply_non_activating_window_style, ensure_native_messaging_manifests, get_cursor_pos_for_window,
};
use protocol::{
    AppConfig, ChatBubblePayload, LocalBridgeFrame, PetInteractPayload, WorkActivity, WorkSource,
    WorkStatePayload, ALPHA_MASK_SIZE,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tokio::sync::{broadcast, mpsc, Notify, RwLock};
use tokio::time::{sleep, Duration};
use wss_relay::spawn_wss_relay_engine;

pub struct SharedAppState {
    pub config: Arc<RwLock<AppConfig>>,
    pub config_path: PathBuf,
    pub config_changed: Arc<Notify>,
    pub alpha_bitmask: Arc<RwLock<Vec<u8>>>,
    pub interactive_mode: Arc<AtomicBool>,
    pub outbound_wss_tx: mpsc::Sender<(String, serde_json::Value)>,
    pub outbound_gemini_tx: broadcast::Sender<LocalBridgeFrame>,
}

fn load_or_init_config() -> (AppConfig, PathBuf) {
    let dir = dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PawLink");
    let _ = std::fs::create_dir_all(&dir);
    let file_path = dir.join("config.json");
    if let Ok(raw) = std::fs::read_to_string(&file_path) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
            return (cfg, file_path);
        }
    }
    let default_cfg = AppConfig::default();
    if let Ok(pretty) = serde_json::to_string_pretty(&default_cfg) {
        let _ = std::fs::write(&file_path, pretty);
    }
    (default_cfg, file_path)
}

#[tauri::command]
async fn get_config(state: State<'_, SharedAppState>) -> Result<AppConfig, String> {
    Ok(state.config.read().await.clone())
}

#[tauri::command]
async fn save_config(
    new_cfg: AppConfig,
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<(), String> {
    let pretty = serde_json::to_string_pretty(&new_cfg).map_err(|e| e.to_string())?;
    std::fs::write(&state.config_path, pretty).map_err(|e| e.to_string())?;
    *state.config.write().await = new_cfg.clone();
    state.config_changed.notify_one();
    let _ = app.emit("config-updated", &new_cfg);
    Ok(())
}

/// Receives 2048-byte packed 128x128 1-bit opacity mask from Canvas whenever sprite frame changes
#[tauri::command]
async fn update_alpha_mask(
    mask: Vec<u8>,
    state: State<'_, SharedAppState>,
) -> Result<(), String> {
    if mask.len() == (ALPHA_MASK_SIZE * ALPHA_MASK_SIZE) / 8 {
        *state.alpha_bitmask.write().await = mask;
    }
    Ok(())
}

/// Toggles non-focus-stealing vs keyboard-focusable mode when opening/closing the mini input box
#[tauri::command]
async fn set_input_focus_mode(
    interactive: bool,
    window: WebviewWindow,
    state: State<'_, SharedAppState>,
) -> Result<(), String> {
    state.interactive_mode.store(interactive, Ordering::Relaxed);
    if interactive {
        let _ = window.set_ignore_cursor_events(false);
    }
    apply_non_activating_window_style(&window, interactive);
    Ok(())
}

#[tauri::command]
async fn send_pet_interaction(
    action: String,
    state: State<'_, SharedAppState>,
) -> Result<(), String> {
    let payload = serde_json::to_value(PetInteractPayload { action }).map_err(|e| e.to_string())?;
    state
        .outbound_wss_tx
        .send(("pet.interact".to_string(), payload))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn send_chat_bubble(
    text: String,
    sticker: Option<String>,
    state: State<'_, SharedAppState>,
) -> Result<(), String> {
    let payload = serde_json::to_value(ChatBubblePayload {
        text,
        sticker,
        ttl_ms: 8_000,
    })
    .map_err(|e| e.to_string())?;
    state
        .outbound_wss_tx
        .send(("chat.bubble".to_string(), payload))
        .await
        .map_err(|e| e.to_string())
}

/// Bidirectional feature: sends an `@Gemini` prompt from the puppy's mini input box directly
/// into the user's open `https://gemini.google.com` browser tab via the MV3 extension bridge!
#[tauri::command]
async fn dispatch_gemini_prompt(
    prompt: String,
    state: State<'_, SharedAppState>,
) -> Result<usize, String> {
    let receivers = state
        .outbound_gemini_tx
        .send(LocalBridgeFrame::GeminiPrompt {
            prompt,
            auto_submit: true,
            focus_tab: true,
        })
        .unwrap_or(0);
    Ok(receivers)
}

pub fn run_tauri_app() {
    let (initial_cfg, cfg_path) = load_or_init_config();
    let config = Arc::new(RwLock::new(initial_cfg));
    let config_changed = Arc::new(Notify::new());

    // Default mask: center region clickable until frontend pushes exact sprite silhouette
    let mut initial_mask = vec![0u8; (ALPHA_MASK_SIZE * ALPHA_MASK_SIZE) / 8];
    for y in 40..118 {
        for x in 32..96 {
            let idx = y * ALPHA_MASK_SIZE + x;
            initial_mask[idx / 8] |= 1 << (idx % 8);
        }
    }
    let alpha_bitmask = Arc::new(RwLock::new(initial_mask));
    let interactive_mode = Arc::new(AtomicBool::new(false));

    let (outbound_wss_tx, outbound_wss_rx) = mpsc::channel::<(String, serde_json::Value)>(64);
    let (outbound_gemini_tx, outbound_gemini_rx) = broadcast::channel::<LocalBridgeFrame>(32);

    let shared_state = SharedAppState {
        config: config.clone(),
        config_path: cfg_path,
        config_changed: config_changed.clone(),
        alpha_bitmask: alpha_bitmask.clone(),
        interactive_mode: interactive_mode.clone(),
        outbound_wss_tx: outbound_wss_tx.clone(),
        outbound_gemini_tx: outbound_gemini_tx.clone(),
    };

    tauri::Builder::default()
        .manage(shared_state)
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            update_alpha_mask,
            set_input_focus_mode,
            send_pet_interaction,
            send_chat_bubble,
            dispatch_gemini_prompt,
        ])
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            }

            if let Ok(exe_path) = std::env::current_exe() {
                ensure_native_messaging_manifests(&exe_path, None);
            }

            // Build system tray menu for zero-clutter control
            let handle = app.handle().clone();
            let item_skin = MenuItem::with_id(&handle, "toggle_skin", "切换皮肤（柴犬 / 白修勾）", true, None::<&str>)?;
            let item_privacy = MenuItem::with_id(&handle, "toggle_privacy", "切换标题隐私脱敏开关", true, None::<&str>)?;
            let item_settings = MenuItem::with_id(&handle, "open_settings", "配对房间与 WSS:443 设置", true, None::<&str>)?;
            let item_reset = MenuItem::with_id(&handle, "reset_pos", "重置小狗到屏幕右下角", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(&handle)?;
            let item_quit = MenuItem::with_id(&handle, "quit", "退出 PawLink", true, None::<&str>)?;

            let tray_menu = Menu::with_items(
                &handle,
                &[&item_skin, &item_privacy, &item_settings, &item_reset, &sep, &item_quit],
            )?;

            let cfg_tray = config.clone();
            let cfg_notify_tray = config_changed.clone();
            let mut tray_builder = TrayIconBuilder::new()
                .menu(&tray_menu)
                .tooltip("PawLink 双人桌面小狗");
            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            let _tray = tray_builder
                .on_menu_event(move |app_handle, event| {
                    let id = event.id().as_ref();
                    match id {
                        "toggle_skin" => {
                            let app_c = app_handle.clone();
                            let cfg_c = cfg_tray.clone();
                            let not_c = cfg_notify_tray.clone();
                            tauri::async_runtime::spawn(async move {
                                let mut g = cfg_c.write().await;
                                g.skin = if g.skin == "shiba" {
                                    "maltese".to_string()
                                } else {
                                    "shiba".to_string()
                                };
                                let clone_cfg = g.clone();
                                drop(g);
                                not_c.notify_one();
                                let _ = app_c.emit("config-updated", &clone_cfg);
                            });
                        }
                        "toggle_privacy" => {
                            let app_c = app_handle.clone();
                            let cfg_c = cfg_tray.clone();
                            tauri::async_runtime::spawn(async move {
                                let mut g = cfg_c.write().await;
                                g.privacy_mask_titles = !g.privacy_mask_titles;
                                let clone_cfg = g.clone();
                                drop(g);
                                let _ = app_c.emit("config-updated", &clone_cfg);
                            });
                        }
                        "open_settings" => {
                            let _ = app_handle.emit("open-settings-panel", ());
                        }
                        "reset_pos" => {
                            if let Some(w) = app_handle.get_webview_window("main") {
                                position_bottom_right(&w);
                            }
                        }
                        "quit" => {
                            app_handle.exit(0);
                        }
                        _ => {}
                    }
                })
                .build(app)?;

            if let Some(main_win) = app.get_webview_window("main") {
                position_bottom_right(&main_win);
                apply_non_activating_window_style(&main_win, false);
                let _ = main_win.set_ignore_cursor_events(true);

                // Spawn 30ms pixel-level click-through polling loop
                let win_clone = main_win.clone();
                let mask_clone = alpha_bitmask.clone();
                let inter_clone = interactive_mode.clone();
                tauri::async_runtime::spawn(async move {
                    let mut currently_ignoring = true;
                    loop {
                        sleep(Duration::from_millis(30)).await;
                        if inter_clone.load(Ordering::Relaxed) {
                            if currently_ignoring {
                                let _ = win_clone.set_ignore_cursor_events(false);
                                currently_ignoring = false;
                            }
                            continue;
                        }

                        let hit = if let Some((rx, ry)) = get_cursor_pos_for_window(&win_clone) {
                            if (0.0..1.0).contains(&rx) && (0.0..1.0).contains(&ry) {
                                let gx = ((rx * ALPHA_MASK_SIZE as f64) as usize)
                                    .min(ALPHA_MASK_SIZE - 1);
                                let gy = ((ry * ALPHA_MASK_SIZE as f64) as usize)
                                    .min(ALPHA_MASK_SIZE - 1);
                                let bit_index = gy * ALPHA_MASK_SIZE + gx;
                                let mask = mask_clone.read().await;
                                (mask[bit_index / 8] & (1 << (bit_index % 8))) != 0
                            } else {
                                false
                            }
                        } else {
                            // Safe fallback on unsupported display server: keep clickable
                            true
                        };

                        let should_ignore = !hit;
                        if should_ignore != currently_ignoring {
                            let _ = win_clone.set_ignore_cursor_events(should_ignore);
                            currently_ignoring = should_ignore;
                        }
                    }
                });
            }

            // Start Local IPC Hub + Multi-Source Detector + WSS:443 Cloud Relay
            let (l3_tx, l3_rx) = mpsc::channel(64);
            let (work_tx, mut work_rx) = mpsc::channel::<WorkStatePayload>(32);
            let latest_snapshot = Arc::new(RwLock::new(WorkStatePayload {
                source: WorkSource::None,
                level: 1,
                activity: WorkActivity::Idle,
                mode: None,
                context_label: "正在悠闲待机".to_string(),
                privacy_masked: true,
            }));

            start_local_ipc_hub(config.clone(), l3_tx, outbound_gemini_rx);

            let cfg_det = config.clone();
            let snap_det = latest_snapshot.clone();
            tauri::async_runtime::spawn(async move {
                run_detector_loop(cfg_det, l3_rx, work_tx, snap_det).await;
            });

            // Forward local work state changes both to local UI (e.g. ai_done celebration!) and remote WSS peer
            let wss_tx_work = outbound_wss_tx.clone();
            let app_work = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Some(ws_payload) = work_rx.recv().await {
                    let _ = app_work.emit("local-work-state", &ws_payload);
                    if let Ok(val) = serde_json::to_value(&ws_payload) {
                        let _ = wss_tx_work.send(("work.state".to_string(), val)).await;
                    }
                }
            });

            spawn_wss_relay_engine(
                app.handle().clone(),
                config.clone(),
                latest_snapshot,
                outbound_wss_rx,
                config_changed,
            );

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running PawLink Tauri application");
}

fn position_bottom_right(win: &WebviewWindow) {
    if let Ok(Some(monitor)) = win.primary_monitor() {
        let work_area = monitor.work_area();
        let size = win.outer_size().unwrap_or(tauri::PhysicalSize {
            width: 280,
            height: 300,
        });
        let x = work_area.position.x + (work_area.size.width as i32) - (size.width as i32) - 36;
        let y = work_area.position.y + (work_area.size.height as i32) - (size.height as i32) - 12;
        let _ = win.set_position(tauri::PhysicalPosition { x, y });
    }
}
