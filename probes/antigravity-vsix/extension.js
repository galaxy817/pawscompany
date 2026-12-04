// PawLink Google Antigravity / VS Code Level-3 Telemetry Probe
// Zero npm dependencies, < 4KB, communicates via OS Native Pipe:
// - macOS/Linux: `/tmp/pawlink-<USER>.sock` Unix Domain Socket
// - Windows: `\\.\pipe\pawlink-<USERNAME>` Named Pipe
// - Fallback: Pure IPv4 literal `http://127.0.0.1:47921/telemetry` (never `localhost`)

const vscode = require("vscode");
const net = require("net");
const http = require("http");
const os = require("os");

const LOCAL_TOKEN = "pawlink-local-v1";

function getNativePipePath() {
  if (process.platform === "win32") {
    const user = process.env.USERNAME || os.userInfo().username || "default";
    return `\\\\.\\pipe\\pawlink-${user}`;
  }
  const user = process.env.USER || os.userInfo().username || "default";
  return `/tmp/pawlink-${user}.sock`;
}

class PawLinkPipeClient {
  constructor() {
    this.socket = null;
    this.connecting = false;
  }

  sendTelemetry(activity, mode) {
    const folder = vscode.workspace.workspaceFolders?.[0]?.name || "";
    const frame = JSON.stringify({
      kind: "telemetry",
      source: "antigravity",
      activity,
      mode: mode || null,
      raw_title: folder || null,
      token: LOCAL_TOKEN,
    });

    if (this.socket && !this.socket.destroyed) {
      this.socket.write(frame + "\n");
      return;
    }

    this.connectAndSend(frame);
  }

  connectAndSend(initialFrame) {
    if (this.connecting) {
      this.sendHttpFallback(initialFrame);
      return;
    }
    this.connecting = true;
    const pipePath = getNativePipePath();
    const sock = net.createConnection(pipePath, () => {
      this.connecting = false;
      this.socket = sock;
      sock.write(initialFrame + "\n");
    });

    sock.on("error", () => {
      this.connecting = false;
      this.socket = null;
      this.sendHttpFallback(initialFrame);
    });

    sock.on("close", () => {
      this.connecting = false;
      this.socket = null;
    });
  }

  sendHttpFallback(jsonBody) {
    const req = http.request(
      {
        host: "127.0.0.1",
        port: 47921,
        path: "/telemetry",
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "Content-Length": Buffer.byteLength(jsonBody),
        },
        timeout: 800,
      },
      (res) => res.resume()
    );
    req.on("error", () => {});
    req.write(jsonBody);
    req.end();
  }

  dispose() {
    if (this.socket) {
      this.socket.destroy();
      this.socket = null;
    }
  }
}

function activate(context) {
  const client = new PawLinkPipeClient();
  let activeAgentTasks = 0;
  let lastKeystrokeMs = 0;
  let lastSentState = "";

  function emitState(activity, mode, force = false) {
    if (!force && activity === lastSentState) return;
    lastSentState = activity;
    client.sendTelemetry(activity, mode);
  }

  // 1. Code editing detection (throttled to 1 packet per 2s)
  context.subscriptions.push(
    vscode.workspace.onDidChangeTextDocument((ev) => {
      if (ev.document.uri.scheme !== "file") return;
      const now = Date.now();
      if (now - lastKeystrokeMs > 2000 && activeAgentTasks === 0) {
        lastKeystrokeMs = now;
        emitState("inputting", "coding", true);
      }
    })
  );

  // 2. Window focus transitions
  context.subscriptions.push(
    vscode.window.onDidChangeWindowState((st) => {
      if (st.focused && activeAgentTasks === 0) {
        emitState("focused", "ide");
      }
    })
  );

  // 3. Tasks & Antigravity Agent terminal execution hooks
  context.subscriptions.push(
    vscode.tasks.onDidStartTask(() => {
      activeAgentTasks++;
      emitState("ai_running", "task", true);
    }),
    vscode.tasks.onDidEndTask(() => {
      activeAgentTasks = Math.max(0, activeAgentTasks - 1);
      if (activeAgentTasks === 0) {
        emitState("ai_done", "task", true);
      }
    })
  );

  if (vscode.window.onDidStartTerminalShellExecution) {
    context.subscriptions.push(
      vscode.window.onDidStartTerminalShellExecution(() => {
        activeAgentTasks++;
        emitState("ai_running", "agent_terminal", true);
      }),
      vscode.window.onDidEndTerminalShellExecution(() => {
        activeAgentTasks = Math.max(0, activeAgentTasks - 1);
        if (activeAgentTasks === 0) {
          emitState("ai_done", "agent_terminal", true);
        }
      })
    );
  }

  // 4. Antigravity Agent artifact / plan / task.md activity watcher
  const agentWatcher = vscode.workspace.createFileSystemWatcher(
    "**/{.gemini/**,.antigravity/**,task.md,implementation_plan.md}"
  );
  let agentSettleTimer = null;
  const onAgentArtifactTouch = () => {
    emitState("ai_running", "antigravity_agent", true);
    if (agentSettleTimer) clearTimeout(agentSettleTimer);
    agentSettleTimer = setTimeout(() => {
      if (activeAgentTasks === 0) {
        emitState("ai_done", "antigravity_agent", true);
      }
    }, 6500);
  };
  agentWatcher.onDidChange(onAgentArtifactTouch);
  agentWatcher.onDidCreate(onAgentArtifactTouch);
  context.subscriptions.push(agentWatcher);

  // 5. Periodic lease heartbeat every 6s while IDE is active
  const timer = setInterval(() => {
    if (activeAgentTasks > 0) {
      client.sendTelemetry("ai_running", "antigravity_agent");
    } else if (Date.now() - lastKeystrokeMs < 5000) {
      client.sendTelemetry("inputting", "coding");
    } else if (vscode.window.state.focused) {
      client.sendTelemetry("focused", "ide");
    }
  }, 6000);

  context.subscriptions.push({
    dispose: () => {
      clearInterval(timer);
      if (agentSettleTimer) clearTimeout(agentSettleTimer);
      client.dispose();
    },
  });

  context.subscriptions.push(
    vscode.commands.registerCommand("pawlink.pingPet", () => {
      client.sendTelemetry("ai_done", "manual_wave");
      vscode.window.setStatusBarMessage("🐾 PawLink: 已向伙伴桌面小狗挥爪！", 3000);
    })
  );

  if (vscode.window.state.focused) {
    emitState("focused", "ide", true);
  }
}

function deactivate() {}

module.exports = { activate, deactivate };
