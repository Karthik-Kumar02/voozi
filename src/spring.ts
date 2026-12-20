// A spring with Apple's two knobs: response (seconds) and damping ratio. Retargeting keeps position and velocity.
export class Spring {
  x: number;
  v: number;
  target: number;
  response: number;
  damping: number;

  constructor(x: number, response = 0.35, damping = 1) {
    this.x = x;
    this.v = 0;
    this.target = x;
    this.response = response;
    this.damping = damping;
  }

  to(target: number, response?: number, damping?: number): this {
    this.target = target;
    if (response !== undefined) this.response = response;
    if (damping !== undefined) this.damping = damping;
    return this;
  }

  snap(x: number): void {
    this.x = this.target = x;
    this.v = 0;
  }

  step(dt: number): void {
    const k = (2 * Math.PI / this.response) ** 2;
    const c = (4 * Math.PI * this.damping) / this.response;
    const h = dt / 4;
    for (let i = 0; i < 4; i++) {
      this.v += (k * (this.target - this.x) - c * this.v) * h;
      this.x += this.v * h;
    }
  }

  get settled(): boolean {
    return Math.abs(this.x - this.target) < 0.001 && Math.abs(this.v) < 0.01;
  }
}

/** Reduced-motion stand-in for a spring: an exponential ease that never overshoots. */
export function reducedStep(x: number, target: number, dt: number): number {
  return x + (target - x) * Math.min(1, dt * 14);
}

/** What the pill looks like at presence p (0 gone, 1 fully there): it materializes out of a blur. */
export function presenceStyle(p: number, reduce: boolean): { opacity: number; scale: number; blurPx: number; dy: number } {
  return {
    opacity: Math.min(1, Math.max(0, p)),
    scale: reduce ? 1 : 0.9 + 0.1 * p,
    blurPx: reduce ? 0 : Math.max(0, (1 - p) * 6),
    dy: reduce ? 0 : (1 - p) * 8,
  };
}
