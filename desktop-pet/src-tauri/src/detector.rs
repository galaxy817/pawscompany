use crate::platform::get_foreground_window_info;
use crate::protocol::{now_ms, AppConfig, WorkActivity, WorkSource, WorkStatePayload};
use std::sync::Arc;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::{mpsc, RwLock};
use tokio::time::{sleep, Duration};

const WARMUP_MS: u64 = 1_500;
const COOLDOWN_MS: u64 = 15_000;
const L3_LEASE_MS: u64 = 12_000;
const DONE_CELEBRATE_MS: u64 = 4_200;

#[derive(Debug, Clone)]
pub struct ProbeSignal {
    pub source: WorkSource,
    pub level: u8,
    pub activity: WorkActivity,
    pub mode: Option<String>,
    pub raw_title: Option<String>,
    pub updated_ms: u64,
}

/// Multi-source arbitrator merging L1/L2 system polling with real-time L3 IPC signals
/// from both Google Antigravity (.vsix) and Gemini Web (MV3 Extension).
pub struct Arbitrator {
    l3_antigravity: Option<ProbeSignal>,
    l3_gemini: Option<ProbeSignal>,
    pending_candidate: Option<(WorkSource, WorkActivity, u64)>,
    published_source: WorkSource,
    published_activity: WorkActivity,
    published_level: u8,
    published_mode: Option<String>,
    published_raw_title: Option<String>,
    last_active_ms: u64,
    done_until_ms: u64,
}

impl Arbitrator {
    pub fn new() -> Self {
        Self {
            l3_antigravity: None,
            l3_gemini: None,
            pending_candidate: None,
            published_source: WorkSource::None,
            published_activity: WorkActivity::Idle,
            published_level: 1,
            published_mode: None,
            published_raw_title: None,
            last_active_ms: 0,
            done_until_ms: 0,
        }
    }

    pub fn ingest_l3(&mut self, sig: ProbeSignal) {
        if sig.activity == WorkActivity::AiDone {
            self.done_until_ms = sig.updated_ms + DONE_CELEBRATE_MS;
        }
        match sig.source {
            WorkSource::Antigravity => self.l3_antigravity = Some(sig),
            WorkSource::GeminiWeb => self.l3_gemini = Some(sig),
            WorkSource::None => {}
        }
    }

    /// Evaluates current best signal across L3 Antigravity, L3 Gemini Web, and L1/L2 OS state,
    /// applying 1.5s warmup for L1/L2 focus changes and 15s anti-flicker cooldown on exit.
    pub fn evaluate(
        &mut self,
        l1_l2_sig: Option<ProbeSignal>,
        cfg: &AppConfig,
    ) -> Option<WorkStatePayload> {
        let now = now_ms();

        // Expire stale L3 leases
        if let Some(ref s) = self.l3_antigravity {
            if now.saturating_sub(s.updated_ms) > L3_LEASE_MS {
                self.l3_antigravity = None;
            }
        }
        if let Some(ref s) = self.l3_gemini {
            if now.saturating_sub(s.updated_ms) > L3_LEASE_MS {
                self.l3_gemini = None;
            }
        }

        // Pick highest-priority candidate: AiDone (within 4s) > AiRunning > Inputting > Focused > Idle
        let mut candidates: Vec<ProbeSignal> = Vec::with_capacity(3);
        if let Some(ref s) = self.l3_antigravity {
            let mut c = s.clone();
            if c.activity == WorkActivity::AiDone && now > self.done_until_ms {
                c.activity = WorkActivity::Focused;
            }
            if c.activity != WorkActivity::Idle {
                candidates.push(c);
            }
        }
        if let Some(ref s) = self.l3_gemini {
            let mut c = s.clone();
            if c.activity == WorkActivity::AiDone && now > self.done_until_ms {
                c.activity = WorkActivity::Focused;
            }
            if c.activity != WorkActivity::Idle {
                candidates.push(c);
            }
        }
        if let Some(s) = l1_l2_sig {
            if s.activity != WorkActivity::Idle {
                candidates.push(s);
            }
        }

        candidates.sort_by(|a, b| {
            b.activity
                .cmp(&a.activity)
                .then_with(|| b.level.cmp(&a.level))
                .then_with(|| b.updated_ms.cmp(&a.updated_ms))
        });

        let best = candidates.into_iter().next();

        let (next_src, next_act, next_lvl, next_mode, next_title) = match best {
            Some(sig) => {
                // L3 events transition immediately; L1/L2 require 1.5s warmup when waking from Idle
                if sig.level < 3 && self.published_activity == WorkActivity::Idle {
                    match self.pending_candidate {
                        Some((ps, pa, start_ms)) if ps == sig.source && pa == sig.activity => {
                            if now.saturating_sub(start_ms) < WARMUP_MS {
                                return None;
                            }
                        }
                        _ => {
                            self.pending_candidate = Some((sig.source, sig.activity, now));
                            return None;
                        }
                    }
                }
                self.pending_candidate = None;
                self.last_active_ms = now;
                (sig.source, sig.activity, sig.level, sig.mode, sig.raw_title)
            }
            None => {
                self.pending_candidate = None;
                // Hold 15s cooldown before dropping back to Idle so brief Alt-Tab doesn't flicker
                if self.published_activity != WorkActivity::Idle
                    && now.saturating_sub(self.last_active_ms) < COOLDOWN_MS
                {
                    return None;
                }
                (WorkSource::None, WorkActivity::Idle, 1, None, None)
            }
        };

        let context_label = format_context_label(
            next_src,
            next_act,
            next_mode.as_deref(),
            next_title.as_deref(),
            cfg.privacy_mask_titles,
        );

        let changed = next_src != self.published_source
            || next_act != self.published_activity
            || next_lvl != self.published_level
            || next_mode != self.published_mode
            || ( !cfg.privacy_mask_titles && next_title != self.published_raw_title );

        if !changed {
            return None;
        }

        self.published_source = next_src;
        self.published_activity = next_act;
        self.published_level = next_lvl;
        self.published_mode = next_mode.clone();
        self.published_raw_title = next_title;

        Some(WorkStatePayload {
            source: next_src,
            level: next_lvl,
            activity: next_act,
            mode: next_mode,
            context_label,
            privacy_masked: cfg.privacy_mask_titles,
        })
    }

    pub fn current_snapshot(&self, cfg: &AppConfig) -> WorkStatePayload {
        WorkStatePayload {
            source: self.published_source,
            level: self.published_level,
            activity: self.published_activity,
            mode: self.published_mode.clone(),
            context_label: format_context_label(
                self.published_source,
                self.published_activity,
                self.published_mode.as_deref(),
                self.published_raw_title.as_deref(),
                cfg.privacy_mask_titles,
            ),
            privacy_masked: cfg.privacy_mask_titles,
        }
    }
}

fn format_context_label(
    source: WorkSource,
    activity: WorkActivity,
    mode: Option<&str>,
    raw_title: Option<&str>,
    mask_titles: bool,
) -> String {
    let clean_title = if mask_titles {
        None
    } else {
        raw_title
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .map(|t| {
                let chars: Vec<char> = t.chars().collect();
                if chars.len() > 22 {
                    format!("{}…", chars[..22].iter().collect::<String>())
                } else {
                    t.to_string()
                }
            })
    };

    match (source, activity) {
        (WorkSource::None, _) | (_, WorkActivity::Idle) => "正在悠闲待机".to_string(),
        (WorkSource::Antigravity, WorkActivity::Focused) => match clean_title {
            Some(p) => format!("Antigravity · 浏览 {}", p),
            None => "打开了 Antigravity 工作区".to_string(),
        },
        (WorkSource::Antigravity, WorkActivity::Inputting) => match clean_title {
            Some(p) => format!("Antigravity · 正在编写 {}", p),
            None => "正在 Antigravity 专注敲代码".to_string(),
        },
        (WorkSource::Antigravity, WorkActivity::AiRunning) => match clean_title {
            Some(p) => format!("Antigravity Agent · 处理 {}", p),
            None => "Antigravity Agent 正在执行任务".to_string(),
        },
        (WorkSource::Antigravity, WorkActivity::AiDone) => {
            "Antigravity Agent 刚完成了任务！".to_string()
        }
        (WorkSource::GeminiWeb, WorkActivity::Focused) => match clean_title {
            Some(t) => format!("网页版 Gemini · 阅读「{}」", t),
            None => "正在浏览网页版 Gemini".to_string(),
        },
        (WorkSource::GeminiWeb, WorkActivity::Inputting) => "正在向网页版 Gemini 输入提问…".to_string(),
        (WorkSource::GeminiWeb, WorkActivity::AiRunning) => match mode {
            Some("deep_research") => "Gemini Deep Research 深度研究中…".to_string(),
            Some("canvas") => "Gemini Canvas 正在流式生成创作…".to_string(),
            _ => "网页版 Gemini 正在思考流式生成中…".to_string(),
        },
        (WorkSource::GeminiWeb, WorkActivity::AiDone) => "网页版 Gemini 回答生成完毕！".to_string(),
    }
}

/// Polls Level 1 (process list + CPU) and Level 2 (foreground OS window title for Antigravity & Gemini Web)
pub fn probe_l1_l2_once(sys: &mut System, enable_l2: bool) -> Option<ProbeSignal> {
    let now = now_ms();

    // Level 2 first (higher specificity: detects both Antigravity foreground project & Gemini Web tab)
    if enable_l2 {
        if let Some((app_name, win_title)) = get_foreground_window_info() {
            let app_lower = app_name.to_lowercase();
            let title_lower = win_title.to_lowercase();

            // Check Gemini Web in foreground browser window title
            if title_lower.contains("google gemini")
                || title_lower == "gemini"
                || title_lower.ends_with("- gemini")
                || title_lower.contains("gemini - google chrome")
                || title_lower.contains("gemini - microsoft edge")
                || title_lower.contains("gemini — mozilla firefox")
                || title_lower.contains("gemini - brave")
            {
                let parsed_topic = extract_gemini_topic(&win_title);
                return Some(ProbeSignal {
                    source: WorkSource::GeminiWeb,
                    level: 2,
                    activity: WorkActivity::Focused,
                    mode: None,
                    raw_title: parsed_topic,
                    updated_ms: now,
                });
            }

            // Check Antigravity foreground window
            if app_lower.contains("antigravity") || title_lower.contains("antigravity") {
                let parsed_proj = extract_antigravity_project(&win_title);
                return Some(ProbeSignal {
                    source: WorkSource::Antigravity,
                    level: 2,
                    activity: WorkActivity::Focused,
                    mode: None,
                    raw_title: parsed_proj,
                    updated_ms: now,
                });
            }
        }
    }

    // Level 1 zero-permission process scan for Antigravity
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cpu(),
    );

    let mut ag_found = false;
    let mut total_ag_cpu: f32 = 0.0;
    for process in sys.processes().values() {
        let name = process.name().to_string_lossy().to_lowercase();
        if name.contains("antigravity") || name == "agy" || name == "agy.exe" {
            ag_found = true;
            total_ag_cpu += process.cpu_usage();
        }
    }

    if ag_found {
        // High CPU bursts inside Antigravity process tree imply compilation / active agent run in L1 mode
        let activity = if total_ag_cpu > 18.0 {
            WorkActivity::Inputting
        } else {
            WorkActivity::Focused
        };
        return Some(ProbeSignal {
            source: WorkSource::Antigravity,
            level: 1,
            activity,
            mode: None,
            raw_title: None,
            updated_ms: now,
        });
    }

    None
}

fn extract_antigravity_project(title: &str) -> Option<String> {
    // Typical VS Code / Antigravity title: "file.rs — my-project — Antigravity" or "my-project - Antigravity"
    let parts: Vec<&str> = title
        .split(|c| c == '—' || c == '-')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.to_lowercase().contains("antigravity"))
        .collect();
    parts.last().map(|s| (*s).to_string())
}

fn extract_gemini_topic(title: &str) -> Option<String> {
    let parts: Vec<&str> = title
        .split(|c| c == '—' || c == '-')
        .map(|s| s.trim())
        .filter(|s| {
            let l = s.to_lowercase();
            !l.is_empty()
                && !l.contains("google gemini")
                && l != "gemini"
                && !l.contains("chrome")
                && !l.contains("edge")
                && !l.contains("safari")
                && !l.contains("firefox")
                && !l.contains("brave")
                && !l.contains("arc")
        })
        .collect();
    parts.first().map(|s| (*s).to_string())
}

pub async fn run_detector_loop(
    config: Arc<RwLock<AppConfig>>,
    mut l3_rx: mpsc::Receiver<ProbeSignal>,
    work_state_tx: mpsc::Sender<WorkStatePayload>,
    latest_snapshot: Arc<RwLock<WorkStatePayload>>,
) {
    let mut sys = System::new();
    let mut arb = Arbitrator::new();
    let mut poll_tick = tokio::time::interval(Duration::from_millis(2500));
    let mut cached_l1_l2: Option<ProbeSignal> = None;

    loop {
        tokio::select! {
            Some(l3_sig) = l3_rx.recv() => {
                arb.ingest_l3(l3_sig);
                let cfg = config.read().await.clone();
                if let Some(next_payload) = arb.evaluate(cached_l1_l2.clone(), &cfg) {
                    *latest_snapshot.write().await = next_payload.clone();
                    let _ = work_state_tx.send(next_payload).await;
                }
            }
            _ = poll_tick.tick() => {
                let cfg = config.read().await.clone();
                // Run blocking OS query on spawn_blocking so async runtime stays ultra-responsive
                let enable_l2 = cfg.enable_l2_window_title;
                cached_l1_l2 = probe_l1_l2_once(&mut sys, enable_l2);
                if let Some(next_payload) = arb.evaluate(cached_l1_l2.clone(), &cfg) {
                    *latest_snapshot.write().await = next_payload.clone();
                    let _ = work_state_tx.send(next_payload).await;
                } else {
                    *latest_snapshot.write().await = arb.current_snapshot(&cfg);
                }
            }
        }
    }
}
