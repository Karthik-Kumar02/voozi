// Mic loudness for the pill: decibels with an auto gain, so quiet, normal and loud speech look different.
// Input is the RMS (0..1, after the downmix) that the capture thread sends.
export const GATE_DB = -60;
export const RANGE_DB = 42;
export const PEAK_START_DB = -12;
export const PEAK_FLOOR_DB = -16;
export const PEAK_DECAY_DB_PER_S = 2;
export const ATTACK_S = 0.04;
export const RELEASE_S = 0.18;
export const TAPE_S = 0.5;

export class AutoGain {
  peakDb = PEAK_START_DB;

  /** rms 0..1 and seconds since the last call, to 0..1. The peak drifts down so a quiet voice fills the range again. */
  level(rms: number, dt: number): number {
    const decayed = this.peakDb - PEAK_DECAY_DB_PER_S * dt;
    const db = 20 * Math.log10(rms);
    if (!Number.isFinite(db) || rms <= 0 || db < GATE_DB) {
      this.peakDb = Math.max(decayed, PEAK_FLOOR_DB);
      return 0;
    }
    this.peakDb = Math.max(decayed, PEAK_FLOOR_DB, db);
    return Math.min(1, Math.max(0, (db - (this.peakDb - RANGE_DB)) / RANGE_DB));
  }
}

export function smooth(prev: number, target: number, dt: number): number {
  const tau = target > prev ? ATTACK_S : RELEASE_S;
  return prev + (target - prev) * (1 - Math.exp(-dt / tau));
}

/** The last TAPE_S seconds of levels, so the pill can draw what was said a moment ago. */
export class LevelTape {
  private t: number[] = [];
  private v: number[] = [];

  push(t: number, v: number): void {
    this.t.push(t);
    this.v.push(v);
    while (this.t.length > 1 && t - this.t[0] > TAPE_S) { this.t.shift(); this.v.shift(); }
  }

  at(t: number): number {
    const n = this.t.length;
    if (n === 0) return 0;
    if (t <= this.t[0]) return this.v[0];
    if (t >= this.t[n - 1]) return this.v[n - 1];
    let i = 1;
    while (this.t[i] < t) i++;
    const k = (t - this.t[i - 1]) / (this.t[i] - this.t[i - 1]);
    return this.v[i - 1] + (this.v[i] - this.v[i - 1]) * k;
  }
}
