// PawLink Gemini Web Content Script (`https://gemini.google.com/*`)
// Strictly privacy-preserving: NEVER reads or transmits prompt body or chat transcript text.
// Captures high-level semantic states (`focused`, `inputting`, `ai_running`, `ai_done`)
// EVEN when this Gemini tab is running Deep Research or streaming in a background tab!

(() => {
  let lastSentActivity = "idle";
  let lastSentTime = 0;
  let typingActiveUntil = 0;
  let wasStreaming = false;
  let streamingMutationScore = 0;
  let lastDomMutationMs = 0;

  function isGeneratingResponse() {
    // 1. Explicit "Stop response" button present during Gemini streaming / Deep Research
    const stopSelectors = [
      'button[aria-label*="Stop"]',
      'button[aria-label*="停止"]',
      'button.stop-button',
      '[data-test-id="stop-button"]',
      'mat-icon[data-mat-icon-name="stop_circle"]',
    ];
    for (const sel of stopSelectors) {
      const el = document.querySelector(sel);
      if (el && el.offsetParent !== null) {
        return true;
      }
    }
    // 2. High-frequency streaming DOM mutations inside response containers within last 900ms
    if (Date.now() - lastDomMutationMs < 900 && streamingMutationScore >= 3) {
      return true;
    }
    return false;
  }

  function detectGeminiMode() {
    const bodyText = document.title || "";
    if (document.querySelector("immersive-editor, canvas-panel, [data-test-id*='canvas']")) {
      return "canvas";
    }
    if (
      document.querySelector("deep-research-panel, [data-test-id*='deep-research']") ||
      bodyText.toLowerCase().includes("deep research")
    ) {
      return "deep_research";
    }
    return "chat";
  }

  function extractConversationTitle() {
    const raw = (document.title || "").trim();
    if (!raw || raw === "Google Gemini" || raw === "Gemini") return "";
    return raw.replace(/\s*[-—]\s*Google Gemini$/i, "").trim();
  }

  function evaluateAndReport(force = false) {
    const now = Date.now();
    const streaming = isGeneratingResponse();
    let activity = "idle";

    if (streaming) {
      wasStreaming = true;
      activity = "ai_running";
    } else if (wasStreaming) {
      // Transitioned from active streaming -> settled! Trigger 4s celebration on both pets!
      wasStreaming = false;
      streamingMutationScore = 0;
      activity = "ai_done";
    } else if (now < typingActiveUntil) {
      activity = "inputting";
    } else if (document.visibilityState === "visible" && document.hasFocus()) {
      activity = "focused";
    } else {
      activity = "idle";
    }

    const shouldSend =
      force ||
      activity !== lastSentActivity ||
      (activity !== "idle" && now - lastSentTime > 4500);

    if (shouldSend) {
      lastSentActivity = activity;
      lastSentTime = now;
      try {
        chrome.runtime.sendMessage({
          type: "PAWLINK_GEMINI_STATE",
          activity,
          mode: detectGeminiMode(),
          rawTitle: extractConversationTitle(),
        });
      } catch (_e) {
        // Extension context reloaded
      }
    }
  }

  // Observe user typing inside Gemini's rich-textarea without reading keystrokes or text!
  document.addEventListener(
    "input",
    (ev) => {
      const target = ev.target;
      if (
        target instanceof HTMLElement &&
        (target.isContentEditable || target.tagName === "TEXTAREA" || target.closest("rich-textarea"))
      ) {
        typingActiveUntil = Date.now() + 3500;
        evaluateAndReport();
      }
    },
    { passive: true, capture: true }
  );

  // Observe streaming mutations cleanly
  const observer = new MutationObserver((mutations) => {
    let relevant = 0;
    for (const m of mutations) {
      if (m.type === "characterData" || m.addedNodes.length > 0) {
        relevant++;
      }
    }
    if (relevant > 0) {
      const now = Date.now();
      if (now - lastDomMutationMs < 1200) {
        streamingMutationScore = Math.min(20, streamingMutationScore + relevant);
      } else {
        streamingMutationScore = 1;
      }
      lastDomMutationMs = now;
    }
  });

  observer.observe(document.documentElement, {
    childList: true,
    subtree: true,
    characterData: true,
  });

  window.addEventListener("focus", () => evaluateAndReport(true));
  window.addEventListener("blur", () => evaluateAndReport(true));
  document.addEventListener("visibilitychange", () => evaluateAndReport(true));
  setInterval(() => evaluateAndReport(false), 1500);

  // Outbound Handler: Receive `@Gemini` prompt from Desktop Pet mini input bar and submit!
  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (!msg || msg.type !== "PAWLINK_INJECT_GEMINI_PROMPT") return false;

    const editor =
      document.querySelector('rich-textarea div[contenteditable="true"]') ||
      document.querySelector('div[contenteditable="true"][role="textbox"]') ||
      document.querySelector('textarea');

    if (!editor) {
      sendResponse({ ok: false, reason: "editor_not_found" });
      return false;
    }

    editor.focus();
    if (editor instanceof HTMLTextAreaElement) {
      editor.value = msg.prompt;
      editor.dispatchEvent(new Event("input", { bubbles: true }));
    } else {
      // Clear existing placeholder paragraph and insert text via execCommand so Angular/Lit state syncs
      document.execCommand("selectAll", false);
      document.execCommand("insertText", false, msg.prompt);
      editor.dispatchEvent(new InputEvent("input", { bubbles: true, data: msg.prompt }));
    }

    if (msg.autoSubmit) {
      setTimeout(() => {
        const sendBtn =
          document.querySelector('button[aria-label*="Send message"]') ||
          document.querySelector('button[aria-label*="发送"]') ||
          document.querySelector("button.send-button") ||
          document.querySelector('rich-textarea ~ * button[aria-disabled="false"]');

        if (sendBtn instanceof HTMLElement) {
          sendBtn.click();
        } else {
          editor.dispatchEvent(
            new KeyboardEvent("keydown", {
              key: "Enter",
              code: "Enter",
              keyCode: 13,
              which: 13,
              bubbles: true,
            })
          );
        }
      }, 180);
    }

    sendResponse({ ok: true });
    return false;
  });
})();
