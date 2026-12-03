// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Per-client in-memory GCRA rate limiter (threat model T9), matching
// `server/totaldrop-store` and `server/rendezvous-worker/src/limit.ts`.
// Counters live strictly in memory under a per-instance random HMAC key and
// are never logged or written to storage.

export const TOO_MANY = "too many requests";

export type RateConfig = {
  burst: number;
  intervalMs: number;
  maxClients: number;
};

export const RATE_DEFAULTS: RateConfig = {
  burst: 60,
  intervalMs: 1_000,
  maxClients: 100_000,
};

export function rateConfig(burst: unknown, intervalMs: unknown): RateConfig {
  const positive = (v: unknown, fallback: number): number => {
    const n = typeof v === "string" && /^[1-9][0-9]{0,8}$/.test(v) ? Number(v) : NaN;
    return Number.isSafeInteger(n) ? n : fallback;
  };
  return {
    ...RATE_DEFAULTS,
    burst: positive(burst, RATE_DEFAULTS.burst),
    intervalMs: positive(intervalMs, RATE_DEFAULTS.intervalMs),
  };
}

export function clientOf(ip: string | null): string {
  if (!ip) return "";
  if (/^[0-9]{1,3}(\.[0-9]{1,3}){3}$/.test(ip)) return ip;
  if (!/^[0-9a-fA-F:.]+$/.test(ip) || ip.length > 45) return "";
  const halves = ip.toLowerCase().split("::");
  if (halves.length > 2) return "";
  const groups = (s: string | undefined): string[] | null => {
    if (!s) return [];
    const out: string[] = [];
    for (const g of s.split(":")) {
      if (/^[0-9]{1,3}(\.[0-9]{1,3}){3}$/.test(g)) {
        const b = g.split(".").map(Number);
        if (b.length !== 4 || b.some((x) => x > 255)) return null;
        const b0 = b[0] ?? 0;
        const b1 = b[1] ?? 0;
        const b2 = b[2] ?? 0;
        const b3 = b[3] ?? 0;
        out.push(((b0 << 8) | b1).toString(16), ((b2 << 8) | b3).toString(16));
      } else if (/^[0-9a-f]{1,4}$/.test(g)) {
        out.push(g);
      } else {
        return null;
      }
    }
    return out;
  };
  const head = groups(halves[0]);
  const tail = halves.length === 2 ? groups(halves[1]) : [];
  if (!head || !tail) return "";
  const missing = 8 - head.length - tail.length;
  if (halves.length === 2 ? missing < 1 : missing !== 0) return "";
  const all = [...head, ...Array<string>(missing).fill("0"), ...tail].map((g) => parseInt(g, 16));
  if (all.slice(0, 5).every((g) => g === 0) && all[5] === 0xffff) {
    const a6 = all[6] ?? 0;
    const a7 = all[7] ?? 0;
    return [a6 >> 8, a6 & 0xff, a7 >> 8, a7 & 0xff].join(".");
  }
  return all
    .slice(0, 4)
    .map((g) => g.toString(16))
    .join(":");
}

export class RateLimiter {
  private readonly config: RateConfig;
  private readonly due = new Map<string, number>();
  private readonly key = crypto.subtle.importKey(
    "raw",
    crypto.getRandomValues(new Uint8Array(32)),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  private lastPrune = 0;

  constructor(config: RateConfig = RATE_DEFAULTS) {
    this.config = config;
  }

  async admit(client: string, now: number): Promise<boolean> {
    const id = await this.hash(client);
    this.prune(now);
    const { burst, intervalMs, maxClients } = this.config;
    const known = this.due.get(id);
    if (known === undefined && this.due.size >= maxClients) return true;
    const next = Math.max(known ?? now, now) + intervalMs;
    if (next - now > burst * intervalMs) return false;
    this.due.set(id, next);
    return true;
  }

  get size(): number {
    return this.due.size;
  }

  private async hash(client: string): Promise<string> {
    const mac = await crypto.subtle.sign("HMAC", await this.key, new TextEncoder().encode(client));
    return Array.from(new Uint8Array(mac, 0, 16), (b) => b.toString(16).padStart(2, "0")).join("");
  }

  prune(now: number): void {
    if (now - this.lastPrune < this.config.intervalMs) return;
    this.sweep(now);
  }

  sweep(now: number): void {
    this.lastPrune = now;
    for (const [id, due] of this.due) {
      if (due <= now) this.due.delete(id);
    }
  }
}
