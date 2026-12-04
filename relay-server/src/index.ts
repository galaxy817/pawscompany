import { DurableObject } from "cloudflare:workers";

export interface Env {
  PAW_ROOMS: DurableObjectNamespace<PawRoom>;
}

/**
 * Zero-Idle-Billing WSS:443 Relay Room using Cloudflare Durable Objects WebSocket Hibernation API.
 * Bind a custom domain in Cloudflare Dashboard so both Mainland China direct & Global VPN TUN connect on TCP:443!
 */
export class PawRoom extends DurableObject {
  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    // Auto-respond to WebSocket ping/pong frames at edge without waking hibernated Durable Object
    this.ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  async fetch(request: Request): Promise<Response> {
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
      return new Response("PawLink WSS:443 Relay Ready", { status: 200 });
    }

    const pair = new WebSocketPair();
    const [client, server] = Object.values(pair);
    this.ctx.acceptWebSocket(server);
    return new Response(null, { status: 101, webSocket: client });
  }

  async webSocketMessage(ws: WebSocket, message: string | ArrayBuffer): Promise<void> {
    // Fan out message to the partner's connected pet in the same room (excluding sender)
    for (const peer of this.ctx.getWebSockets()) {
      if (peer !== ws) {
        try {
          peer.send(message);
        } catch {
          try {
            peer.close(1011, "stale");
          } catch {}
        }
      }
    }
  }

  async webSocketClose(ws: WebSocket, code: number, reason: string): Promise<void> {
    try {
      ws.close(code, reason);
    } catch {}
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    const room = (url.searchParams.get("room") || "default").slice(0, 64);
    const id = env.PAW_ROOMS.idFromName(room);
    return env.PAW_ROOMS.get(id).fetch(request);
  },
};
