// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The nameplate directory: which small numbers are in use, retired after a
// failed code, or resting before reuse. It holds no mailbox contents and no
// client addresses; mailboxes live in their own Durable Objects.

import { DurableObject } from "cloudflare:workers";

import { admitCounted, ensureAlarm, finishAlarm } from "./alarm";
import { RateLimiter, TOO_MANY, rateConfig } from "./limit";
import { hex, randomBytes } from "./messages";

export const LIMITS = {
  /** An allocated nameplate waits this long for its second claim. */
  unclaimedTtl: 15 * 60_000,
  /** Hard cap on the life of any mailbox. */
  mailboxTtl: 60 * 60_000,
  /** A nameplate stays retired this long after a counted scary close. */
  retireFor: 24 * 60 * 60_000,
  /** A freed nameplate rests this long before reuse, while others are free. */
  cooldown: 10 * 60_000,
  /** Most nameplates in use at once. */
  maxNameplates: 100_000,
  /** Scary closes within this window that count as an attack wave… */
  scaryWindow: 10 * 60_000,
  scaryThreshold: 100,
  /** …delay every allocation by this much. */
  waveDelay: 2_000,
};

export type Allocation = { nameplate: number; token: string; mailbox: string };
export type Lookup = { mailbox: string; token: string; created: number };

/** Overrides of the per-client limit, for the end-to-end tests only
 * (`wrangler dev --var`). Production sets neither. */
export interface DirectoryEnv {
  RATE_BURST?: string;
  RATE_INTERVAL_MS?: string;
}

export class Directory extends DurableObject<DirectoryEnv> {
  /** Per-client counters, in memory only (`limit.ts`). This object sees
   * every allocation and every mailbox opening, so one count covers the
   * whole service, not one Cloudflare location. */
  private readonly limiter: RateLimiter;

  constructor(ctx: DurableObjectState, env: DirectoryEnv) {
    super(ctx, env);
    this.limiter = new RateLimiter(rateConfig(env.RATE_BURST, env.RATE_INTERVAL_MS));
    ctx.blockConcurrencyWhile(async () => this.schema());
  }

  /** Every request costs the same however many nameplates are in use: no
   * query here reads more rows than it changes or returns. Numbers come
   * from `pool` (freed numbers, lowest first) or, when it is empty, from
   * one past the highest number handed out so far; `state` keeps that mark
   * and the count of active nameplates. */
  private schema(): void {
    const sql = this.ctx.storage.sql;
    sql.exec(`
      CREATE TABLE IF NOT EXISTS active (
        n INTEGER PRIMARY KEY,
        mailbox TEXT NOT NULL,
        token TEXT NOT NULL,
        created INTEGER NOT NULL,
        full INTEGER NOT NULL DEFAULT 0
      );
      CREATE TABLE IF NOT EXISTS resting (
        n INTEGER PRIMARY KEY,
        until INTEGER NOT NULL,
        retired INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS scary (t INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS pool (n INTEGER PRIMARY KEY);
      CREATE INDEX IF NOT EXISTS active_full_created ON active (full, created);
      CREATE INDEX IF NOT EXISTS resting_until ON resting (until);
      CREATE INDEX IF NOT EXISTS resting_cooling ON resting (retired, n);
      CREATE INDEX IF NOT EXISTS scary_t ON scary (t);
    `);
    const has = sql
      .exec<{ c: number }>("SELECT count(*) AS c FROM sqlite_master WHERE name = 'state'")
      .one().c;
    if (has) return;
    // First start with this layout: rebuild the mark, the count and the
    // pool once from the tables an earlier version left.
    sql.exec(`
      CREATE TABLE state (
        id INTEGER PRIMARY KEY CHECK (id = 0),
        high INTEGER NOT NULL,
        active INTEGER NOT NULL
      );
      INSERT INTO state (id, high, active) VALUES (0,
        coalesce((SELECT max(n) FROM (SELECT n FROM active UNION ALL SELECT n FROM resting)), 0),
        (SELECT count(*) FROM active));
      WITH RECURSIVE k(n) AS (
        SELECT 1 WHERE (SELECT high FROM state) >= 1
        UNION ALL SELECT n + 1 FROM k WHERE n < (SELECT high FROM state)
      )
      INSERT INTO pool (n) SELECT n FROM k
        WHERE n NOT IN (SELECT n FROM active) AND n NOT IN (SELECT n FROM resting);
    `);
  }

  private now(): number {
    return Date.now();
  }

  private state(): { high: number; active: number } {
    return this.ctx.storage.sql
      .exec<{ high: number; active: number }>("SELECT high, active FROM state WHERE id = 0")
      .one();
  }

  /** Move expired nameplates to resting in bounded atomic batches instead
   * of issuing two SQL queries per row (#768). Each branch reads only
   * expired rows through `active_full_created`. */
  private expireActive(now: number, limit = 1_000): void {
    const sql = this.ctx.storage.sql;
    const unclaimedCutoff = now - LIMITS.unclaimedTtl;
    const mailboxCutoff = now - LIMITS.mailboxTtl;
    const restUntil = now + LIMITS.cooldown;
    this.ctx.storage.transactionSync(() => {
      const removed = sql
        .exec<{ n: number }>(
          `DELETE FROM active
           WHERE n IN (
             SELECT n FROM (
               SELECT n FROM active WHERE full = 0 AND created < ?1 ORDER BY created, n LIMIT ?3
             )
             UNION ALL
             SELECT n FROM (
               SELECT n FROM active WHERE full = 1 AND created < ?2 ORDER BY created, n LIMIT ?3
             )
             LIMIT ?3
           )
           RETURNING n`,
          unclaimedCutoff,
          mailboxCutoff,
          limit,
        )
        .toArray();
      if (removed.length > 0) {
        // Cloudflare DO SQLite caps bound parameters at 100 per statement:
        // 45 rows * 2 params = 90 params per bulk INSERT.
        const batchSize = 45;
        for (let i = 0; i < removed.length; i += batchSize) {
          const chunk = removed.slice(i, i + batchSize);
          const placeholders = chunk.map(() => "(?, ?, 0)").join(", ");
          const params: number[] = [];
          for (const row of chunk) params.push(row.n, restUntil);
          sql.exec(
            `INSERT OR REPLACE INTO resting (n, until, retired) VALUES ${placeholders}`,
            ...params,
          );
        }
        sql.exec("UPDATE state SET active = max(0, active - ?) WHERE id = 0", removed.length);
      }
    });
  }

  /** Numbers whose rest is over go back to the pool. */
  private freeRested(now: number): void {
    const sql = this.ctx.storage.sql;
    sql.exec(
      `INSERT OR IGNORE INTO pool (n) SELECT n FROM resting
       WHERE until <= ? AND n NOT IN (SELECT n FROM active)`,
      now,
    );
    sql.exec("DELETE FROM resting WHERE until <= ?", now);
  }

  /** Count one request of `client`; whether it is allowed. While any
   * client is counted the alarm stays set, so its counter is forgotten in
   * time (`alarm.ts`). */
  private async admit(client: string): Promise<boolean> {
    return admitCounted(this.ctx.storage, this.limiter, client, this.now());
  }

  /** Count one incoming `/v0/allocate` upgrade before accepting its WebSocket
   * (#677), matching the Rust server's upgrade-time rate check. */
  async admitAllocate(client: string): Promise<boolean> {
    return this.admit(client);
  }

  /** Allocate a nameplate for `client` (`clientOf` in `limit.ts`). When
   * `alreadyAdmitted` is true, `/v0/allocate` has already counted this
   * connection at WebSocket upgrade. */
  async allocate(client: string, alreadyAdmitted = false): Promise<Allocation | { error: string }> {
    if (!alreadyAdmitted && !(await this.admit(client))) return { error: TOO_MANY };
    const sql = this.ctx.storage.sql;
    let now = this.now();
    const scary = sql
      .exec<{ c: number }>(
        "SELECT count(*) AS c FROM (SELECT 1 FROM scary WHERE t > ? LIMIT ?)",
        now - LIMITS.scaryWindow,
        LIMITS.scaryThreshold,
      )
      .one().c;
    if (scary >= LIMITS.scaryThreshold) {
      await new Promise((r) => setTimeout(r, LIMITS.waveDelay));
      now = this.now();
    }
    this.expireActive(now);
    this.freeRested(now);
    const state = this.state();
    if (state.active >= LIMITS.maxNameplates) return { error: "server busy" };
    // The lowest freed number, else a new one, else (when all are in use or
    // resting) the lowest that is only cooling down, never a retired one.
    let n = sql.exec<{ n: number }>("SELECT n FROM pool ORDER BY n LIMIT 1").toArray()[0]?.n ?? 0;
    if (n) {
      sql.exec("DELETE FROM pool WHERE n = ?", n);
    } else if (state.high < LIMITS.maxNameplates * 4) {
      n = state.high + 1;
      sql.exec("UPDATE state SET high = ? WHERE id = 0", n);
    } else {
      n =
        sql
          .exec<{ n: number }>("SELECT n FROM resting WHERE retired = 0 ORDER BY n LIMIT 1")
          .toArray()[0]?.n ?? 0;
      if (!n) return { error: "server busy" };
      sql.exec("DELETE FROM resting WHERE n = ?", n);
    }
    const token = hex(randomBytes(16));
    const mailbox = hex(randomBytes(16));
    sql.exec(
      "INSERT INTO active (n, mailbox, token, created) VALUES (?, ?, ?, ?)",
      n,
      mailbox,
      token,
      now,
    );
    sql.exec("UPDATE state SET active = active + 1 WHERE id = 0");
    // `admit` has set the alarm already while it counted this client; the
    // nameplate's expiry must not depend on that, so check it here too.
    await ensureAlarm(this.ctx.storage, now);
    return { nameplate: n, token, mailbox };
  }

  /** The live mailbox of nameplate `n`, looked up for `client` when it
   * opens that mailbox. An expired row is not returned; allocation and the
   * alarm move it to resting. A lookup the Worker tries again after a
   * failed call may be counted twice. */
  async lookup(n: number, client: string): Promise<Lookup | null | { error: string }> {
    if (!(await this.admit(client))) return { error: TOO_MANY };
    const now = this.now();
    const row = this.ctx.storage.sql
      .exec<{ mailbox: string; token: string; created: number }>(
        `SELECT mailbox, token, created FROM active
         WHERE n = ? AND created >= ? AND (full = 1 OR created >= ?)`,
        n,
        now - LIMITS.mailboxTtl,
        now - LIMITS.unclaimedTtl,
      )
      .toArray()[0];
    return row ?? null;
  }

  async markFull(n: number, mailbox: string): Promise<void> {
    this.ctx.storage.sql.exec("UPDATE active SET full = 1 WHERE n = ? AND mailbox = ?", n, mailbox);
  }

  async release(n: number, mailbox: string, retire: boolean): Promise<void> {
    const sql = this.ctx.storage.sql;
    const now = this.now();
    const row = sql
      .exec<{ n: number }>("SELECT n FROM active WHERE n = ? AND mailbox = ?", n, mailbox)
      .toArray()[0];
    if (!row && !retire) return;
    // Already handed out again: the new holder's code is not touched.
    if (!row && sql.exec("SELECT 1 FROM active WHERE n = ?", n).toArray().length) return;
    // Already retired: idempotent retry or stale mailbox must not double-count scary (#768).
    if (!row && retire) {
      const resting = sql
        .exec<{ retired: number }>("SELECT retired FROM resting WHERE n = ?", n)
        .toArray()[0];
      if (resting?.retired === 1) return;
    }
    if (row) {
      sql.exec("DELETE FROM active WHERE n = ? AND mailbox = ?", n, mailbox);
      sql.exec("UPDATE state SET active = active - 1 WHERE id = 0");
    }
    // A retired number must not be handed out again from the pool either.
    sql.exec("DELETE FROM pool WHERE n = ?", n);
    sql.exec(
      "INSERT OR REPLACE INTO resting (n, until, retired) VALUES (?, ?, ?)",
      n,
      now + (retire ? LIMITS.retireFor : LIMITS.cooldown),
      retire ? 1 : 0,
    );
    if (retire) sql.exec("INSERT INTO scary (t) VALUES (?)", now);
    await ensureAlarm(this.ctx.storage, now);
  }

  async alarm(): Promise<void> {
    const sql = this.ctx.storage.sql;
    const now = this.now();
    this.expireActive(now);
    this.freeRested(now);
    sql.exec("DELETE FROM scary WHERE t <= ?", now - LIMITS.scaryWindow);
    const left = sql
      .exec<{ x: number }>(
        "SELECT EXISTS (SELECT 1 FROM active) OR EXISTS (SELECT 1 FROM resting) AS x",
      )
      .one().x;
    await finishAlarm(this.ctx.storage, this.limiter, left !== 0, now);
  }
}
