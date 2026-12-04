// PawLink Gemini Web Bidirectional Bridge - Background Service Worker (Manifest V3)
// Dual-channel TUN Fake-IP immune transport:
// 1. Primary: Chrome Native Messaging (`com.pawlink.bridge`) over OS stdio (0% network stack + keeps SW alive!)
// 2. Fallback: Pure IPv4 literal `ws://127.0.0.1:47921/bridge` & `http://127.0.0.1:47921/telemetry`

const NATIVE_HOST_NAME = "com.pawlink.bridge";
const LOOPBACK_WS_URL = "ws://127.0.0.1:47921/bridge?client=gemini_mv3";
const LOOPBACK_HTTP_URL = "http://127.0.0.1:47921/telemetry";
const LOCAL_TOKEN = "pawlink-local-v1";

let nativePort = null;
let wsClient = null;
let reconnectTimer = null;

function handleInboundFromDesktopPet(frame) {
  if (!frame || frame.kind !== "gemini_prompt" || !frame.prompt) return;
  dispatchPromptToGeminiTab(frame.prompt, frame.auto_submit !== false, frame.focus_tab !== false);
}

function connectTransport() {
  if (nativePort || (wsClient && wsClient.readyState === WebSocket.OPEN)) {
    return;
  }

  // Attempt Priority 1: OS Native Messaging (`stdio` pipe, immune to all proxies/TUN/CSP)
  try {
    const port = chrome.runtime.connectNative(NATIVE_HOST_NAME);
    let established = false;

    port.onMessage.addListener((msg) => {
      established = true;
      handleInboundFromDesktopPet(msg);
    });

    port.onDisconnect.addListener(() => {
      nativePort = null;
      // Fallback seamlessly to pure IPv4 127.0.0.1 WebSocket if Native Host wasn't registered yet
      connectLoopbackWebSocket();
    });

    nativePort = port;
    port.postMessage({ kind: "ping" });
    setTimeout(() => {
      if (!established && !nativePort) {
        connectLoopbackWebSocket();
      }
    }, 600);
  } catch (_err) {
    nativePort = null;
    connectLoopbackWebSocket();
  }
}

function connectLoopbackWebSocket() {
  if (nativePort || (wsClient && wsClient.readyState <= WebSocket.OPEN)) {
    return;
  }
  try {
    const ws = new WebSocket(LOOPBACK_WS_URL);
    wsClient = ws;

    ws.onmessage = (ev) => {
      try {
        const parsed = JSON.parse(ev.data);
        handleInboundFromDesktopPet(parsed);
      } catch (_e) {
        // ignore malformed frames
      }
    };

    ws.onclose = () => {
      wsClient = null;
      scheduleReconnect();
    };

    ws.onerror = () => {
      try {
        ws.close();
      } catch (_e) {}
    };
  } catch (_e) {
    wsClient = null;
    scheduleReconnect();
  }
}

function scheduleReconnect() {
  if (reconnectTimer) return;
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null;
    connectTransport();
  }, 2500);
}

function sendFrameToDesktopPet(frame) {
  const enriched = { ...frame, token: LOCAL_TOKEN };

  if (nativePort) {
    try {
      nativePort.postMessage(enriched);
      return;
    } catch (_e) {
      nativePort = null;
    }
  }

  if (wsClient && wsClient.readyState === WebSocket.OPEN) {
    wsClient.send(JSON.stringify(enriched));
    return;
  }

  // Instant one-shot HTTP fallback to 127.0.0.1 while WebSocket reconnects
  fetch(LOOPBACK_HTTP_URL, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(enriched),
  }).catch(() => {});

  connectTransport();
}

async function dispatchPromptToGeminiTab(promptText, autoSubmit, focusTab) {
  const tabs = await chrome.tabs.query({ url: "https://gemini.google.com/*" });
  if (tabs.length > 0 && tabs[0].id) {
    const targetTab = tabs[0];
    if (focusTab) {
      await chrome.tabs.update(targetTab.id, { active: true });
      if (targetTab.windowId) {
        await chrome.windows.update(targetTab.windowId, { focused: true });
      }
    }
    chrome.tabs.sendMessage(targetTab.id, {
      type: "PAWLINK_INJECT_GEMINI_PROMPT",
      prompt: promptText,
      autoSubmit,
    });
  } else {
    // Open a new Gemini tab and inject once loaded
    const created = await chrome.tabs.create({
      url: "https://gemini.google.com/app",
      active: focusTab,
    });
    if (!created.id) return;
    const tabId = created.id;
    const listener = (updatedId, changeInfo) => {
      if (updatedId === tabId && changeInfo.status === "complete") {
        chrome.tabs.onUpdated.removeListener(listener);
        setTimeout(() => {
          chrome.tabs.sendMessage(tabId, {
            type: "PAWLINK_INJECT_GEMINI_PROMPT",
            prompt: promptText,
            autoSubmit,
          });
        }, 1200);
      }
    };
    chrome.tabs.onUpdated.addListener(listener);
  }
}

chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (message && message.type === "PAWLINK_GEMINI_STATE") {
    sendFrameToDesktopPet({
      kind: "telemetry",
      source: "gemini_web",
      activity: message.activity,
      mode: message.mode || null,
      raw_title: message.rawTitle || null,
    });
    sendResponse({ ok: true });
  }
  return false;
});

chrome.runtime.onStartup.addListener(connectTransport);
chrome.runtime.onInstalled.addListener(connectTransport);
connectTransport();
