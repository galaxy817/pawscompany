import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { InteractAction, PetFSM, WorkStateSnapshot } from "./fsm";
import { PixelPuppyRenderer, SkinType } from "./spriteEngine";

interface AppConfig {
  room_code: string;
  sender_id: string;
  nickname: string;
  relay_mode: "supabase" | "custom_wss";
  supabase_url: string;
  supabase_anon_key: string;
  custom_wss_url: string;
  skin: SkinType;
  custom_sprite_data_url: string | null;
  privacy_mask_titles: boolean;
  enable_l2_window_title: boolean;
  local_ipc_token: string;
}

interface WssEnvelope {
  v: number;
  room: string;
  seq: number;
  sender: string;
  ts: number;
  type: string;
  payload: Record<string, unknown>;
}

const canvas = document.getElementById("pet-canvas") as HTMLCanvasElement;
const statusBubble = document.getElementById("status-bubble") as HTMLDivElement;
const bubbleBadge = document.getElementById("bubble-badge") as HTMLSpanElement;
const bubbleText = document.getElementById("bubble-text") as HTMLSpanElement;
const quickMenu = document.getElementById("quick-menu") as HTMLDivElement;
const miniInputBar = document.getElementById("mini-input-bar") as HTMLDivElement;
const miniTextInput = document.getElementById("mini-text-input") as HTMLInputElement;
const miniSendBtn = document.getElementById("mini-send-btn") as HTMLButtonElement;
const modePeerBtn = document.getElementById("mode-peer") as HTMLButtonElement;
const modeGeminiBtn = document.getElementById("mode-gemini") as HTMLButtonElement;
const settingsPanel = document.getElementById("settings-panel") as HTMLDivElement;
const relayDot = document.getElementById("relay-dot") as HTMLSpanElement;

const fsm = new PetFSM();
const renderer = new PixelPuppyRenderer(canvas);
const appWin = getCurrentWindow();

let currentConfig: AppConfig = {
  room_code: "paw-demo01",
  sender_id: "local",
  nickname: "伙伴",
  relay_mode: "supabase",
  supabase_url: "",
  supabase_anon_key: "",
  custom_wss_url: "",
  skin: "shiba",
  custom_sprite_data_url: null,
  privacy_mask_titles: true,
  enable_l2_window_title: true,
  local_ipc_token: "pawlink-local-v1",
};

let inputTargetMode: "peer" | "gemini" = "peer";
let transientBubbleUntil = 0;
let quickMenuTimer: number | null = null;

function showTransientBubble(badge: string, badgeClass: string, text: string, ttlMs = 8000): void {
  bubbleBadge.textContent = badge;
  bubbleBadge.className = `badge ${badgeClass}`;
  bubbleText.textContent = text;
  statusBubble.classList.remove("hidden");
  transientBubbleUntil = Date.now() + ttlMs;
}

function updateAmbientWorkBubble(work: WorkStateSnapshot, isOnline: boolean): void {
  if (Date.now() < transientBubbleUntil) return;
  if (!isOnline || work.activity === "idle" || work.source === "none") {
    statusBubble.classList.add("hidden");
    return;
  }
  const isGemini = work.source === "gemini_web";
  bubbleBadge.textContent = isGemini ? "✨ Gemini" : "⚡ Antigravity";
  bubbleBadge.className = `badge ${isGemini ? "gemini" : "antigravity"}`;
  bubbleText.textContent = work.context_label;
  statusBubble.classList.remove("hidden");
}

async function openInteractiveOverlay(which: "input" | "settings"): Promise<void> {
  quickMenu.classList.add("hidden");
  await invoke("set_input_focus_mode", { interactive: true });
  if (which === "input") {
    settingsPanel.classList.add("hidden");
    miniInputBar.classList.remove("hidden");
    setTimeout(() => miniTextInput.focus(), 40);
  } else {
    miniInputBar.classList.add("hidden");
    populateSettingsForm();
    settingsPanel.classList.remove("hidden");
  }
  syncAlphaMaskNow();
}

async function closeInteractiveOverlays(): Promise<void> {
  miniInputBar.classList.add("hidden");
  settingsPanel.classList.add("hidden");
  await invoke("set_input_focus_mode", { interactive: false });
  syncAlphaMaskNow();
}

function setInputMode(mode: "peer" | "gemini"): void {
  inputTargetMode = mode;
  modePeerBtn.classList.toggle("active", mode === "peer");
  modeGeminiBtn.classList.toggle("active", mode === "gemini");
  miniTextInput.placeholder =
    mode === "gemini"
      ? "输入问题直接投递至本机网页版 Gemini…"
      : "给对方发气泡悄悄话（输入 @g 可直发 Gemini）…";
}

modePeerBtn.addEventListener("click", () => setInputMode("peer"));
modeGeminiBtn.addEventListener("click", () => setInputMode("gemini"));

async function submitMiniInput(stickerOnly?: string): Promise<void> {
  const raw = miniTextInput.value.trim();
  if (!stickerOnly && !raw) {
    await closeInteractiveOverlays();
    return;
  }

  const isGeminiPrefix = /^@(g|gemini)\s+/i.test(raw);
  if (!stickerOnly && (inputTargetMode === "gemini" || isGeminiPrefix)) {
    const cleanPrompt = raw.replace(/^@(g|gemini)\s+/i, "").trim();
    if (cleanPrompt) {
      const count = await invoke<number>("dispatch_gemini_prompt", { prompt: cleanPrompt });
      miniTextInput.value = "";
      await closeInteractiveOverlays();
      showTransientBubble(
        "✨ Gemini",
        "gemini",
        count > 0
          ? "已投递至网页版 Gemini 并开始生成！"
          : "请先在浏览器启用 PawLink Gemini 扩展并打开 gemini.google.com",
        4500
      );
      return;
    }
  }

  const textToSend = raw || (stickerOnly ? `${stickerOnly}` : "");
  await invoke("send_chat_bubble", {
    text: textToSend,
    sticker: stickerOnly ?? null,
  });
  miniTextInput.value = "";
  await closeInteractiveOverlays();
  fsm.triggerInteraction("paw", 2500);
  showTransientBubble("我", "chat", `${stickerOnly ? stickerOnly + " " : ""}${raw}`, 5000);
}

miniSendBtn.addEventListener("click", () => {
  void submitMiniInput();
});

miniTextInput.addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    void submitMiniInput();
  } else if (e.key === "Escape") {
    e.preventDefault();
    void closeInteractiveOverlays();
  }
});

document.querySelectorAll<HTMLSpanElement>(".sticker-btn").forEach((el) => {
  el.addEventListener("click", () => {
    const st = el.dataset.sticker;
    if (st) void submitMiniInput(st);
  });
});

let pointerDownPos: { x: number; y: number; time: number } | null = null;

canvas.addEventListener("mousedown", (e) => {
  if (e.button === 0) {
    pointerDownPos = { x: e.clientX, y: e.clientY, time: Date.now() };
  }
});

canvas.addEventListener("mousemove", (e) => {
  if (pointerDownPos && e.buttons === 1) {
    const dist = Math.hypot(e.clientX - pointerDownPos.x, e.clientY - pointerDownPos.y);
    if (dist > 6) {
      pointerDownPos = null;
      void appWin.startDragging();
    }
  }
});

canvas.addEventListener("mouseup", (e) => {
  if (e.button === 0 && pointerDownPos) {
    const elapsed = Date.now() - pointerDownPos.time;
    pointerDownPos = null;
    if (elapsed < 350) {
      toggleQuickMenu();
    }
  }
});

canvas.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  toggleQuickMenu();
});

function toggleQuickMenu(): void {
  if (!miniInputBar.classList.contains("hidden") || !settingsPanel.classList.contains("hidden")) {
    return;
  }
  quickMenu.classList.toggle("hidden");
  syncAlphaMaskNow();
  if (quickMenuTimer) window.clearTimeout(quickMenuTimer);
  if (!quickMenu.classList.contains("hidden")) {
    quickMenuTimer = window.setTimeout(() => {
      quickMenu.classList.add("hidden");
      syncAlphaMaskNow();
    }, 6000);
  }
}

quickMenu.addEventListener("click", (e) => {
  const btn = (e.target as HTMLElement).closest("button");
  if (!btn) return;
  const act = btn.dataset.action;
  if (act === "paw" || act === "pat" || act === "poke") {
    quickMenu.classList.add("hidden");
    fsm.triggerInteraction(act as InteractAction);
    void invoke("send_pet_interaction", { action: act });
    const labels: Record<string, string> = {
      paw: "向伙伴伸出了小爪子 🐾",
      pat: "隔空摸了摸伙伴的小狗 🤍",
      poke: "戳了戳伙伴的小狗 👉",
    };
    showTransientBubble("互动", "chat", labels[act], 3600);
    syncAlphaMaskNow();
  } else if (act === "open-input") {
    void openInteractiveOverlay("input");
  } else if (act === "open-settings") {
    void openInteractiveOverlay("settings");
  }
});

const cfgRoom = document.getElementById("cfg-room") as HTMLInputElement;
const cfgNick = document.getElementById("cfg-nick") as HTMLInputElement;
const cfgSkin = document.getElementById("cfg-skin") as HTMLSelectElement;
const cfgSpriteFile = document.getElementById("cfg-sprite-file") as HTMLInputElement;
const cfgRelayMode = document.getElementById("cfg-relay-mode") as HTMLSelectElement;
const sbFields = document.getElementById("supabase-fields") as HTMLDivElement;
const wssFields = document.getElementById("custom-wss-fields") as HTMLDivElement;
const cfgSbUrl = document.getElementById("cfg-sb-url") as HTMLInputElement;
const cfgSbKey = document.getElementById("cfg-sb-key") as HTMLInputElement;
const cfgWssUrl = document.getElementById("cfg-wss-url") as HTMLInputElement;
const cfgPrivacy = document.getElementById("cfg-privacy") as HTMLInputElement;

function populateSettingsForm(): void {
  cfgRoom.value = currentConfig.room_code;
  cfgNick.value = currentConfig.nickname;
  cfgSkin.value = currentConfig.skin;
  cfgRelayMode.value = currentConfig.relay_mode;
  cfgSbUrl.value = currentConfig.supabase_url;
  cfgSbKey.value = currentConfig.supabase_anon_key;
  cfgWssUrl.value = currentConfig.custom_wss_url;
  cfgPrivacy.checked = currentConfig.privacy_mask_titles;
  toggleRelayFields();
}

function toggleRelayFields(): void {
  const isSb = cfgRelayMode.value === "supabase";
  sbFields.classList.toggle("hidden", !isSb);
  wssFields.classList.toggle("hidden", isSb);
}

cfgRelayMode.addEventListener("change", toggleRelayFields);

cfgSpriteFile.addEventListener("change", () => {
  const file = cfgSpriteFile.files?.[0];
  if (!file) return;
  const reader = new FileReader();
  reader.onload = () => {
    currentConfig.custom_sprite_data_url = reader.result as string;
    currentConfig.skin = "custom";
    cfgSkin.value = "custom";
    renderer.setCustomSpriteSheet(currentConfig.custom_sprite_data_url);
  };
  reader.readAsDataURL(file);
});

document.getElementById("settings-close")?.addEventListener("click", () => {
  void closeInteractiveOverlays();
});

document.getElementById("cfg-save-btn")?.addEventListener("click", async () => {
  currentConfig = {
    ...currentConfig,
    room_code: cfgRoom.value.trim() || "paw-demo01",
    nickname: cfgNick.value.trim() || "伙伴",
    skin: cfgSkin.value as SkinType,
    relay_mode: cfgRelayMode.value as "supabase" | "custom_wss",
    supabase_url: cfgSbUrl.value.trim(),
    supabase_anon_key: cfgSbKey.value.trim(),
    custom_wss_url: cfgWssUrl.value.trim(),
    privacy_mask_titles: cfgPrivacy.checked,
  };
  await invoke("save_config", { newCfg: currentConfig });
  await closeInteractiveOverlays();
  showTransientBubble("设置", "gemini", "配置已保存，正在静默同步连接…", 3000);
});

let lastMaskPushMs = 0;
function syncAlphaMaskNow(): void {
  const extraRects: DOMRect[] = [];
  for (const el of [quickMenu, miniInputBar, settingsPanel]) {
    if (!el.classList.contains("hidden")) {
      extraRects.push(el.getBoundingClientRect());
    }
  }
  const mask = renderer.computeAlphaBitmask(extraRects);
  lastMaskPushMs = performance.now();
  void invoke("update_alpha_mask", { mask });
}

let lastRenderMs = 0;
function animationLoop(nowPerf: number): void {
  const snap = fsm.getCurrentState();
  const frameInterval = 1000 / snap.targetFps;

  if (nowPerf - lastRenderMs >= frameInterval) {
    lastRenderMs = nowPerf;
    renderer.renderFrame(currentConfig.skin, snap.state, snap.interactAction, Date.now());
    updateAmbientWorkBubble(snap.peerWork, snap.isPeerOnline);

    if (nowPerf - lastMaskPushMs > 280) {
      syncAlphaMaskNow();
    }
  }
  requestAnimationFrame(animationLoop);
}

async function bootstrap(): Promise<void> {
  try {
    currentConfig = await invoke<AppConfig>("get_config");
    if (currentConfig.custom_sprite_data_url) {
      renderer.setCustomSpriteSheet(currentConfig.custom_sprite_data_url);
    }
  } catch {
    // Fallback for preview testing
  }

  // Cheerful startup wave & welcome bubble so user immediately spots the puppy at bottom-right!
  fsm.triggerInteraction("paw", 5500);
  const unconfigured = !currentConfig.supabase_url && !currentConfig.custom_wss_url;
  showTransientBubble(
    "🐾 PawLink",
    "chat",
    unconfigured
      ? "汪！我在右下角啦～点我选 ⚙️ 填入配对密钥吧！"
      : "汪！PawLink 已启动，正在静默连线伙伴…",
    6500
  );

  await listen<AppConfig>("config-updated", (ev) => {
    currentConfig = ev.payload;
    if (currentConfig.custom_sprite_data_url) {
      renderer.setCustomSpriteSheet(currentConfig.custom_sprite_data_url);
    }
  });

  await listen("open-settings-panel", () => {
    void openInteractiveOverlay("settings");
  });

  await listen<{ state: string }>("relay-status", (ev) => {
    const st = ev.payload.state;
    if (st === "connected") {
      relayDot.textContent = "● WSS:443 已加密互联";
      relayDot.classList.add("ok");
    } else if (st === "reconnecting") {
      relayDot.textContent = "● 网络切换静默重连中…";
      relayDot.classList.remove("ok");
    } else {
      relayDot.textContent = "● 点此配置房间与 WSS:443";
      relayDot.classList.remove("ok");
    }
  });

  await listen<WorkStateSnapshot>("local-work-state", (ev) => {
    if (ev.payload.activity === "ai_done") {
      fsm.triggerInteraction("celebrate", 4000);
      const badge = ev.payload.source === "gemini_web" ? "✨ 本机 Gemini" : "⚡ 本机 Antigravity";
      showTransientBubble(
        badge,
        ev.payload.source === "gemini_web" ? "gemini" : "antigravity",
        ev.payload.context_label,
        4200
      );
    }
  });

  await listen<WssEnvelope>("peer-envelope", (ev) => {
    const env = ev.payload;
    fsm.markPeerSeen();
    if (env.type === "work.state") {
      fsm.updatePeerWork(env.payload as unknown as WorkStateSnapshot);
    } else if (env.type === "pet.interact") {
      const act = (env.payload.action as InteractAction) || "paw";
      fsm.triggerInteraction(act, 3800);
      const incomingText: Record<string, string> = {
        paw: "伙伴的小狗向你伸爪击掌啦 🐾",
        pat: "伙伴隔空摸了摸你的头 🤍",
        poke: "伙伴戳了戳你，快看看 Ta 👉",
        celebrate: "伙伴发来开心庆祝 🎉",
      };
      showTransientBubble("伙伴互动", "chat", incomingText[act] || "收到伙伴互动！", 4500);
    } else if (env.type === "chat.bubble") {
      const text = String(env.payload.text || "");
      const sticker = env.payload.sticker ? `${String(env.payload.sticker)} ` : "";
      const ttl = Number(env.payload.ttl_ms) || 8000;
      fsm.triggerInteraction("paw", 3200);
      showTransientBubble("伙伴传信", "chat", `${sticker}${text}`, ttl);
    }
  });

  // Render first frame immediately before syncing hitmask so initial silhouette is exact
  renderer.renderFrame(currentConfig.skin, "TwoWayAction", "paw", Date.now());
  syncAlphaMaskNow();
  requestAnimationFrame(animationLoop);
}

void bootstrap();
