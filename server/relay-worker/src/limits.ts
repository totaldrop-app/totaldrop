// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Configurable relay session caps (ADR 0027). Kept apart from pair.ts so that
// Node's test runner tests it directly without the Workers runtime.

/** Default maximum bytes one side may send per relay connection (2 GiB). */
export const DEFAULT_SESSION_BYTES = 2 * 1024 * 1024 * 1024;

/** Default maximum duration of one relay connection (2 hours, in ms). */
export const DEFAULT_SESSION_TIME = 2 * 60 * 60 * 1000;

export interface LimitEnv {
  RELAY_SESSION_BYTES?: string;
  RELAY_SESSION_MS?: string;
}

export interface SessionLimits {
  bytes: number;
  time: number;
}

/** Parse a positive base-10 safe integer from an env string, falling back on
 * missing, empty, zero, negative, non-digit, or unsafe values. */
export function parsePositiveInt(raw: string | undefined, fallback: number): number {
  if (raw === undefined) return fallback;
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return fallback;
  const n = Number(trimmed);
  if (!Number.isSafeInteger(n) || n <= 0) return fallback;
  return n;
}

/** Resolve relay session limits from Worker environment bindings. */
export function sessionLimits(env: LimitEnv | undefined): SessionLimits {
  return {
    bytes: parsePositiveInt(env?.RELAY_SESSION_BYTES, DEFAULT_SESSION_BYTES),
    time: parsePositiveInt(env?.RELAY_SESSION_MS, DEFAULT_SESSION_TIME),
  };
}
