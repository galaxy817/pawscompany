import { InteractAction, PetStateName } from "./fsm";

export type SkinType = "shiba" | "maltese" | "custom";

interface Palette {
  coatMain: string;
  coatShade: string;
  bellyCream: string;
  outline: string;
  blush: string;
  collar: string;
  bell: string;
}

const SHIBA_PALETTE: Palette = {
  coatMain: "#eb984e",
  coatShade: "#c8762e",
  bellyCream: "#fff8eb",
  outline: "#362419",
  blush: "#ff9ea8",
  collar: "#e11d48",
  bell: "#fbbf24",
};

const MALTESE_PALETTE: Palette = {
  coatMain: "#ffffff",
  coatShade: "#e2e8f0",
  bellyCream: "#f8fafc",
  outline: "#334155",
  blush: "#fda4af",
  collar: "#60a5fa",
  bell: "#fde047",
};

const MASK_GRID = 128;

export class PixelPuppyRenderer {
  private ctx: CanvasRenderingContext2D;
  private maskCanvas: HTMLCanvasElement;
  private maskCtx: CanvasRenderingContext2D;
  private walkX = 0;
  private walkDir = 1;
  private customSheet: HTMLImageElement | null = null;
  private customFrames = 4;

  constructor(private canvas: HTMLCanvasElement) {
    const c = canvas.getContext("2d", { willReadFrequently: true });
    if (!c) throw new Error("2D canvas unavailable");
    this.ctx = c;
    this.ctx.imageSmoothingEnabled = false;

    this.maskCanvas = document.createElement("canvas");
    this.maskCanvas.width = MASK_GRID;
    this.maskCanvas.height = MASK_GRID;
    const mc = this.maskCanvas.getContext("2d", { willReadFrequently: true });
    if (!mc) throw new Error("Mask canvas unavailable");
    this.maskCtx = mc;
  }

  public setCustomSpriteSheet(dataUrl: string | null): void {
    if (!dataUrl) {
      this.customSheet = null;
      return;
    }
    const img = new Image();
    img.onload = () => {
      this.customSheet = img;
      this.customFrames = Math.max(1, Math.round(img.width / Math.max(1, img.height)));
    };
    img.src = dataUrl;
  }

  public renderFrame(
    skin: SkinType,
    state: PetStateName,
    interact: InteractAction | null,
    tickMs: number
  ): void {
    const w = this.canvas.width;
    const h = this.canvas.height;
    this.ctx.clearRect(0, 0, w, h);

    // Update horizontal walking patrol offset during WorkInput ("coding" / "composing prompt")
    if (state === "WorkInput") {
      this.walkX += this.walkDir * 0.85;
      if (this.walkX > 34) this.walkDir = -1;
      if (this.walkX < -34) this.walkDir = 1;
    } else {
      this.walkX *= 0.85;
    }

    if (skin === "custom" && this.customSheet) {
      this.drawCustomSheet(state, tickMs);
      return;
    }

    const pal = skin === "maltese" ? MALTESE_PALETTE : SHIBA_PALETTE;
    this.drawProceduralPuppy(pal, skin, state, interact, tickMs);
  }

  private drawCustomSheet(state: PetStateName, tickMs: number): void {
    if (!this.customSheet) return;
    const frameW = Math.floor(this.customSheet.width / this.customFrames);
    const frameH = this.customSheet.height;
    const speed = state === "PeerOffline" ? 600 : state === "IdleDoze" ? 350 : 140;
    const idx = Math.floor(tickMs / speed) % this.customFrames;
    const destSize = 136;
    const dx = Math.round((this.canvas.width - destSize) / 2 + this.walkX);
    const dy = this.canvas.height - destSize - 38;

    this.ctx.save();
    this.ctx.imageSmoothingEnabled = false;
    if (this.walkDir < 0) {
      this.ctx.translate(dx + destSize, dy);
      this.ctx.scale(-1, 1);
      this.ctx.drawImage(this.customSheet, idx * frameW, 0, frameW, frameH, 0, 0, destSize, destSize);
    } else {
      this.ctx.drawImage(this.customSheet, idx * frameW, 0, frameW, frameH, dx, dy, destSize, destSize);
    }
    this.ctx.restore();
  }

  private drawProceduralPuppy(
    pal: Palette,
    skin: SkinType,
    state: PetStateName,
    interact: InteractAction | null,
    tickMs: number
  ): void {
    const scale = 4; // 1 logical pixel = 4x4 physical canvas pixels
    const phase = Math.floor(tickMs / 180);
    const jumpY =
      state === "WorkAIDone" || (state === "TwoWayAction" && (interact === "poke" || interact === "celebrate"))
        ? Math.round(Math.abs(Math.sin(tickMs / 130)) * -18)
        : state === "WorkInput"
        ? (phase % 2) * -3
        : 0;

    const originX = Math.round(this.canvas.width / 2 - 16 * scale + this.walkX);
    const originY = Math.round(this.canvas.height - 38 * scale + jumpY - 12);

    const px = (gx: number, gy: number, gw: number, gh: number, color: string) => {
      const rx = this.walkDir < 0 ? 32 - gx - gw : gx;
      this.ctx.fillStyle = color;
      this.ctx.fillRect(originX + rx * scale, originY + gy * scale, gw * scale, gh * scale);
    };

    // Soft ground shadow
    this.ctx.fillStyle = "rgba(15, 23, 42, 0.22)";
    this.ctx.beginPath();
    this.ctx.ellipse(
      this.canvas.width / 2 + this.walkX,
      this.canvas.height - 42,
      42 + jumpY * 0.4,
      9,
      0,
      0,
      Math.PI * 2
    );
    this.ctx.fill();

    const isSleeping = state === "PeerOffline" || state === "IdleDoze";

    if (isSleeping) {
      // Lying curled posture (low-profile, cozy breathing)
      const breath = Math.floor(tickMs / 900) % 2;
      // Bodyloaf
      px(6, 17 + breath, 20, 9 - breath, pal.outline);
      px(7, 18 + breath, 18, 7 - breath, pal.coatMain);
      px(9, 21, 14, 4, pal.bellyCream);
      // Head resting low
      px(5, 11 + breath, 16, 11, pal.outline);
      px(6, 12 + breath, 14, 9, pal.coatMain);
      px(7, 16 + breath, 12, 5, pal.bellyCream);
      // Ears (floppy on Maltese, pointy on Shiba)
      if (skin === "maltese") {
        px(3, 13 + breath, 3, 6, pal.outline);
        px(4, 14 + breath, 2, 4, pal.coatShade);
        px(20, 13 + breath, 3, 6, pal.outline);
        px(20, 14 + breath, 2, 4, pal.coatShade);
        // Cute top bow for Maltese
        px(11, 10 + breath, 4, 2, "#f43f5e");
      } else {
        px(6, 8 + breath, 4, 4, pal.outline);
        px(7, 9 + breath, 2, 3, pal.coatMain);
        px(16, 8 + breath, 4, 4, pal.outline);
        px(17, 9 + breath, 2, 3, pal.coatMain);
      }
      // Closed sleeping eyes
      px(8, 16 + breath, 3, 1, pal.outline);
      px(15, 16 + breath, 3, 1, pal.outline);
      px(12, 17 + breath, 2, 1, pal.outline);
      // Resting front paws
      px(7, 24, 4, 2, pal.bellyCream);
      px(15, 24, 4, 2, pal.bellyCream);

      if (state === "PeerOffline") {
        // Floating Zzz pixel letters
        this.ctx.fillStyle = "#cbd5e1";
        this.ctx.font = "bold 13px monospace";
        const zOffset = (Math.floor(tickMs / 700) % 3) * 5;
        this.ctx.fillText("Zzz", originX + 86, originY + 34 - zOffset);
      }
      return;
    }

    // Standing / Sitting / Active AI Companion Postures
    const tailWag = phase % 2 === 0 ? 0 : 2;
    // Wagging curled tail
    px(23, 14 + tailWag, 5, 5, pal.outline);
    px(24, 15 + tailWag, 3, 3, skin === "shiba" ? pal.bellyCream : pal.coatMain);

    // Torso
    px(8, 16, 16, 10, pal.outline);
    px(9, 17, 14, 8, pal.coatMain);
    px(11, 18, 10, 7, pal.bellyCream);

    // Collar & golden bell
    px(9, 16, 14, 2, pal.collar);
    px(15, 17, 2, 2, pal.bell);

    // Ears
    if (skin === "maltese") {
      // Fluffy drop ears + pink bow
      px(4, 7, 4, 8, pal.outline);
      px(5, 8, 2, 6, pal.coatShade);
      px(24, 7, 4, 8, pal.outline);
      px(25, 8, 2, 6, pal.coatShade);
      px(14, 4, 4, 2, "#fb7185");
    } else {
      // Pointy Shiba ears
      px(7, 3, 5, 5, pal.outline);
      px(8, 4, 3, 4, pal.coatMain);
      px(20, 3, 5, 5, pal.outline);
      px(21, 4, 3, 4, pal.coatMain);
    }

    // Head
    px(6, 6, 20, 12, pal.outline);
    px(7, 7, 18, 10, pal.coatMain);
    if (skin === "shiba") {
      px(7, 7, 18, 2, pal.coatShade);
      px(10, 10, 2, 1, pal.bellyCream);
      px(20, 10, 2, 1, pal.bellyCream);
    }
    px(8, 12, 16, 5, pal.bellyCream);

    // Facial expressions by state
    const isHappySquint =
      state === "WorkAIDone" || (state === "TwoWayAction" && (interact === "pat" || interact === "celebrate"));
    if (isHappySquint) {
      // ^ ^ happy eyes
      px(9, 11, 3, 1, pal.outline);
      px(20, 11, 3, 1, pal.outline);
    } else {
      // Sparkling awake eyes
      px(9, 10, 3, 3, pal.outline);
      px(9, 10, 1, 1, "#ffffff");
      px(20, 10, 3, 3, pal.outline);
      px(20, 10, 1, 1, "#ffffff");
    }

    // Rosy cheeks, nose & happy tongue
    px(7, 13, 3, 2, pal.blush);
    px(22, 13, 3, 2, pal.blush);
    px(15, 13, 2, 2, pal.outline);
    px(13, 15, 6, 1, pal.outline);
    if (state === "WorkAIRun" || state === "WorkAIDone" || state === "TwoWayAction") {
      px(15, 16, 2, 2, "#fb7185");
    }

    // Legs & Paws (supports standing wave / paw extension!)
    const raiseLeftPaw =
      (state === "TwoWayAction" && interact === "paw") ||
      (state === "WorkAIRun" && phase % 2 === 0) ||
      state === "WorkAIDone";
    const raiseRightPaw = state === "WorkAIRun" && phase % 2 === 1;

    if (raiseLeftPaw) {
      // Extended left paw waving / high-fiving!
      px(4, 15, 5, 4, pal.outline);
      px(5, 16, 3, 2, pal.bellyCream);
    } else {
      const stepL = state === "WorkInput" && phase % 2 === 0 ? -1 : 0;
      px(9, 25 + stepL, 4, 4, pal.outline);
      px(10, 25 + stepL, 2, 3, pal.bellyCream);
    }

    if (raiseRightPaw) {
      px(23, 15, 5, 4, pal.outline);
      px(24, 16, 3, 2, pal.bellyCream);
    } else {
      const stepR = state === "WorkInput" && phase % 2 === 1 ? -1 : 0;
      px(19, 25 + stepR, 4, 4, pal.outline);
      px(20, 25 + stepR, 2, 3, pal.bellyCream);
    }

    // Decorative ambient particles for AI Running / Patting / Celebration
    if (state === "WorkAIRun") {
      this.ctx.fillStyle = "#38bdf8";
      this.ctx.font = "14px sans-serif";
      const floatY = (phase % 3) * 4;
      this.ctx.fillText("✦", originX + 6, originY + 18 - floatY);
      this.ctx.fillStyle = "#fbbf24";
      this.ctx.fillText("✦", originX + 108, originY + 26 - (12 - floatY));
    } else if (state === "TwoWayAction" && interact === "pat") {
      this.ctx.fillStyle = "#fb7185";
      this.ctx.font = "15px sans-serif";
      this.ctx.fillText("♥", originX + 54, originY + 4 - (phase % 3) * 4);
    } else if (state === "WorkAIDone") {
      this.ctx.fillStyle = "#facc15";
      this.ctx.font = "15px sans-serif";
      this.ctx.fillText("★", originX + 10, originY + 8);
      this.ctx.fillText("★", originX + 104, originY + 8);
    }
  }

  /**
   * Generates a 2048-byte (128x128 1-bit) hitmask combining the non-transparent pixels on the
   * puppy canvas AND any currently visible interactive DOM overlays (quick menu / settings).
   */
  public computeAlphaBitmask(extraRects: DOMRect[]): number[] {
    this.maskCtx.clearRect(0, 0, MASK_GRID, MASK_GRID);
    this.maskCtx.drawImage(this.canvas, 0, 0, MASK_GRID, MASK_GRID);

    const sx = MASK_GRID / this.canvas.width;
    const sy = MASK_GRID / this.canvas.height;
    this.maskCtx.fillStyle = "rgba(255,255,255,1)";
    for (const r of extraRects) {
      if (r.width > 0 && r.height > 0) {
        this.maskCtx.fillRect(
          Math.floor(r.left * sx),
          Math.floor(r.top * sy),
          Math.ceil(r.width * sx),
          Math.ceil(r.height * sy)
        );
      }
    }

    const imgData = this.maskCtx.getImageData(0, 0, MASK_GRID, MASK_GRID).data;
    const packed = new Array<number>((MASK_GRID * MASK_GRID) / 8).fill(0);
    for (let i = 0; i < MASK_GRID * MASK_GRID; i++) {
      const alpha = imgData[i * 4 + 3];
      if (alpha > 20) {
        packed[i >> 3] |= 1 << (i & 7);
      }
    }
    return packed;
  }
}
