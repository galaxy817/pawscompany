export type PetStateName =
  | "PeerOffline"
  | "IdleDoze"
  | "WorkFocus"
  | "WorkInput"
  | "WorkAIRun"
  | "WorkAIDone"
  | "TwoWayAction";

export type InteractAction = "paw" | "pat" | "poke" | "celebrate";

export type WorkSource = "none" | "antigravity" | "gemini_web";
export type WorkActivity = "idle" | "focused" | "inputting" | "ai_running" | "ai_done";

export interface WorkStateSnapshot {
  source: WorkSource;
  level: number;
  activity: WorkActivity;
  mode?: string;
  context_label: string;
  privacy_masked: boolean;
}

const PEER_OFFLINE_TIMEOUT_MS = 25_000;
const INTERACT_DURATION_MS = 3_600;

/**
 * Preemptive Priority Finite State Machine:
 * P0 (TwoWayAction / Bubble) > P1 (Peer AI Work: Antigravity or Gemini Web) > P2 (IdleDoze / PeerOffline)
 */
export class PetFSM {
  private peerLastSeenMs = 0;
  private peerWork: WorkStateSnapshot = {
    source: "none",
    level: 1,
    activity: "idle",
    context_label: "",
    privacy_masked: true,
  };

  private activeInteract: { action: InteractAction; untilMs: number } | null = null;

  public markPeerSeen(now = Date.now()): void {
    this.peerLastSeenMs = now;
  }

  public updatePeerWork(work: WorkStateSnapshot, now = Date.now()): void {
    this.peerLastSeenMs = now;
    this.peerWork = work;
  }

  public triggerInteraction(action: InteractAction, durationMs = INTERACT_DURATION_MS, now = Date.now()): void {
    this.activeInteract = {
      action,
      untilMs: now + durationMs,
    };
  }

  public getCurrentState(now = Date.now()): {
    state: PetStateName;
    interactAction: InteractAction | null;
    targetFps: number;
    peerWork: WorkStateSnapshot;
    isPeerOnline: boolean;
  } {
    // P0: Two-way active interaction preempts everything
    if (this.activeInteract && now < this.activeInteract.untilMs) {
      return {
        state: "TwoWayAction",
        interactAction: this.activeInteract.action,
        targetFps: 30,
        peerWork: this.peerWork,
        isPeerOnline: this.isPeerOnline(now),
      };
    }
    this.activeInteract = null;

    // Check online status (ignores transient <6s VPN switch drops because timeout is 25s)
    const online = this.isPeerOnline(now);
    if (!online) {
      return {
        state: "PeerOffline",
        interactAction: null,
        targetFps: 2, // Ultra-low CPU sleep mode
        peerWork: this.peerWork,
        isPeerOnline: false,
      };
    }

    // P1: Remote peer's Google Antigravity or Gemini Web activity
    switch (this.peerWork.activity) {
      case "ai_done":
        return {
          state: "WorkAIDone",
          interactAction: "celebrate",
          targetFps: 30,
          peerWork: this.peerWork,
          isPeerOnline: true,
        };
      case "ai_running":
        return {
          state: "WorkAIRun",
          interactAction: null,
          targetFps: 24,
          peerWork: this.peerWork,
          isPeerOnline: true,
        };
      case "inputting":
        return {
          state: "WorkInput",
          interactAction: null,
          targetFps: 24,
          peerWork: this.peerWork,
          isPeerOnline: true,
        };
      case "focused":
        return {
          state: "WorkFocus",
          interactAction: null,
          targetFps: 15,
          peerWork: this.peerWork,
          isPeerOnline: true,
        };
      case "idle":
      default:
        // P2: Online relaxed dozing
        return {
          state: "IdleDoze",
          interactAction: null,
          targetFps: 6,
          peerWork: this.peerWork,
          isPeerOnline: true,
        };
    }
  }

  private isPeerOnline(now: number): boolean {
    return this.peerLastSeenMs > 0 && now - this.peerLastSeenMs < PEER_OFFLINE_TIMEOUT_MS;
  }
}
