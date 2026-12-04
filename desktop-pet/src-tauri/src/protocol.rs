use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LOOPBACK_PORT: u16 = 47921;
pub const ALPHA_MASK_SIZE: usize = 128; // 128x128 = 16384 pixels -> 2048 bytes bitmask

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelayMode {
    Supabase,
    CustomWss,
}

impl Default for RelayMode {
    fn default() -> Self {
        Self::Supabase
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub room_code: String,
    pub sender_id: String,
    pub nickname: String,
    pub relay_mode: RelayMode,
    /// e.g. "https://xyzcompany.supabase.co"
    pub supabase_url: String,
    /// Supabase publishable / anon key
    pub supabase_anon_key: String,
    /// e.g. "wss://relay.yourdomain.com/ws" (TCP:443)
    pub custom_wss_url: String,
    /// "shiba" | "maltese" | "custom"
    pub skin: String,
    /// Optional base64 data URL for user-imported sprite sheet
    pub custom_sprite_data_url: Option<String>,
    /// Default true: hides raw project names & Gemini conversation titles
    pub privacy_mask_titles: bool,
    /// Enable Level 2 OS window title detection fallback
    pub enable_l2_window_title: bool,
    /// Shared secret for local 127.0.0.1 loopback IPC
    pub local_ipc_token: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        let os_tag = if cfg!(target_os = "macos") {
            "mac"
        } else if cfg!(target_os = "windows") {
            "win"
        } else {
            "desk"
        };
        let suffix: u32 = rand::random::<u16>() as u32;
        Self {
            room_code: "paw-demo01".to_string(),
            sender_id: format!("{}_{:04x}", os_tag, suffix),
            nickname: if cfg!(target_os = "macos") {
                "Mac 伙伴".to_string()
            } else {
                "Win 伙伴".to_string()
            },
            relay_mode: RelayMode::Supabase,
            supabase_url: String::new(),
            supabase_anon_key: String::new(),
            custom_wss_url: String::new(),
            skin: "shiba".to_string(),
            custom_sprite_data_url: None,
            privacy_mask_titles: true,
            enable_l2_window_title: true,
            local_ipc_token: "pawlink-local-v1".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkSource {
    None,
    Antigravity,
    GeminiWeb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkActivity {
    Idle = 0,
    Focused = 1,
    Inputting = 2,
    AiRunning = 3,
    AiDone = 4,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkStatePayload {
    pub source: WorkSource,
    pub level: u8,
    pub activity: WorkActivity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    pub context_label: String,
    pub privacy_masked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresencePayload {
    pub status: String,
    pub active_source: WorkSource,
    pub os: String,
    pub nickname: String,
    pub skin: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PetInteractPayload {
    pub action: String, // "paw" | "pat" | "poke" | "celebrate"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatBubblePayload {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sticker: Option<String>,
    pub ttl_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WssEnvelope {
    pub v: u8,
    pub room: String,
    pub seq: u64,
    pub sender: String,
    pub ts: u64,
    #[serde(rename = "type")]
    pub msg_type: String,
    pub payload: serde_json::Value,
}

impl WssEnvelope {
    pub fn new(room: &str, seq: u64, sender: &str, msg_type: &str, payload: serde_json::Value) -> Self {
        Self {
            v: 1,
            room: room.to_string(),
            seq,
            sender: sender.to_string(),
            ts: now_ms(),
            msg_type: msg_type.to_string(),
            payload,
        }
    }
}

/// Inbound/Outbound frames exchanged over Native Messaging / Unix Socket / Named Pipe / 127.0.0.1
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LocalBridgeFrame {
    /// Sent by Antigravity .vsix or Gemini MV3 Extension -> Tauri Desktop Pet
    Telemetry {
        source: WorkSource,
        activity: WorkActivity,
        #[serde(default)]
        mode: Option<String>,
        #[serde(default)]
        raw_title: Option<String>,
        #[serde(default)]
        token: Option<String>,
    },
    /// Sent by Tauri Desktop Pet -> Gemini MV3 Extension to inject & submit a prompt
    GeminiPrompt {
        prompt: String,
        auto_submit: bool,
        focus_tab: bool,
    },
    /// Heartbeat ack on local IPC
    Ping,
    Pong {
        version: String,
    },
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
