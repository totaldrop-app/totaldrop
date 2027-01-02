// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// One mailbox: at most two sides, opaque messages between them, and the
// rules that limit an attacker to one guess per code. Each mailbox is its
// own Durable Object, named by its random mailbox ID, and erases all of its
// storage when both sides have left or when it expires.

import { DurableObject } from "cloudflare:workers";

import type { Directory } from "./directory";
import { LIMITS } from "./directory";
import {
  MAX_CLIENT_MESSAGE,
  decodeClient,
  hex,
  type Mood,
  randomBytes,
  sameBytes,
  server,
  unhex,
} from "./messages";
import { withRetry } from "./retry";

/** Most connections a mailbox holds that have not claimed a side yet. A
 * newer one pushes out the oldest, so idle connections can delay a real
 * claim by a moment at most, never keep it out. */
const MAX_UNCLAIMED = 2;
/** WebSocket readyState OPEN (the runtime has no WebSocket.OPEN). */
const OPEN = 1;
/** Hard cap on lingering closed sockets while a side is still unclaimed
 * (above a single client's 60-request burst so unauthenticated CLOSING
 * sockets cannot lock out a real claim, #768). */
const MAX_LINGERING = 128;
/** Tighter lingering cap once both sides have already claimed. */
const MAX_LINGERING_FULL = 8;
/** A connection that has not claimed a side by then is closed, as on the
 * Rust server; otherwise anyone who knows a nameplate could hold
 * connections on someone else's mailbox until it expires. */
const CLAIM_TIMEOUT = 10_000;
/** Retry interval when a scary retirement could not reach Directory during
 * finish() (typically during an attack wave; #768). */
const RETIRE_RETRY_DELAY = 30_000;
/** Upper bound on retrying a failed scary retirement after finish() (#1044),
 * so a permanent Directory failure cannot keep a tombstone DO alive forever. */
const RETIRE_RETRY_BUDGET = 10 * 60_000;

/** Most messages one side may post. */
const MAX_MESSAGES_PER_SIDE = 32;
/** Most messages and bytes buffered for a side that has not arrived yet. */
const MAX_PENDING_MESSAGES = 8;
const MAX_PENDING_BYTES = 32 * 1024;

export interface Env {
  DIRECTORY: DurableObjectNamespace<Directory>;
}

type Attachment = { conn: string; side: number | null; opened?: number; ended?: boolean };

type Meta = { nameplate: number; mailbox: string; token: string; created: number; scared: number };

type Tombstone = {
  until: number;
  nameplate: number | null;
  mailbox: string | null;
  retire: number;
  retire_until: number | null;
};

class Refusal extends Error {}

export class Mailbox extends DurableObject<Env> {
  /** True once finish() has started in this isolate, blocking zombie re-init. */
  private finished = false;
  /** True once deleteAll() cleared SQLite without recreating tables (for DO GC). */
  private wiped = false;
  /** True if a counted scary close happened, so a retry in finish() still retires. */
  private retired = false;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    ctx.blockConcurrencyWhile(async () => this.schema());
  }

  private schema(): void {
    const sql = this.ctx.storage.sql;
    sql.exec(`
        CREATE TABLE IF NOT EXISTS meta (
          id INTEGER PRIMARY KEY CHECK (id = 0),
          nameplate INTEGER NOT NULL,
          mailbox TEXT NOT NULL,
          token TEXT NOT NULL,
          created INTEGER NOT NULL,
          released INTEGER NOT NULL DEFAULT 0,
          scared INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS sides (
          side INTEGER PRIMARY KEY,
          conn TEXT NOT NULL,
          posted INTEGER NOT NULL DEFAULT 0,
          closed INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS pending (
          id INTEGER PRIMARY KEY AUTOINCREMENT,
          from_side INTEGER NOT NULL,
          phase TEXT NOT NULL,
          body BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS tombstone (
          id INTEGER PRIMARY KEY CHECK (id = 0),
          until INTEGER NOT NULL,
          nameplate INTEGER,
          mailbox TEXT,
          retire INTEGER NOT NULL DEFAULT 0,
          retire_until INTEGER
        );
      `);
    // Upgrade live DOs that created meta/tombstone before these columns existed.
    const metaCols = new Set(
      sql
        .exec<{ name: string }>("PRAGMA table_info(meta)")
        .toArray()
        .map((c) => c.name),
    );
    if (!metaCols.has("scared")) {
      sql.exec("ALTER TABLE meta ADD COLUMN scared INTEGER NOT NULL DEFAULT 0");
    }
    const tombCols = new Set(
      sql
        .exec<{ name: string }>("PRAGMA table_info(tombstone)")
        .toArray()
        .map((c) => c.name),
    );
    if (!tombCols.has("nameplate")) {
      sql.exec("ALTER TABLE tombstone ADD COLUMN nameplate INTEGER");
    }
    if (!tombCols.has("mailbox")) {
      sql.exec("ALTER TABLE tombstone ADD COLUMN mailbox TEXT");
    }
    if (!tombCols.has("retire")) {
      sql.exec("ALTER TABLE tombstone ADD COLUMN retire INTEGER NOT NULL DEFAULT 0");
    }
    if (!tombCols.has("retire_until")) {
      sql.exec("ALTER TABLE tombstone ADD COLUMN retire_until INTEGER");
    }
  }

  private meta(): Meta | null {
    if (this.wiped) return null;
    return (
      this.ctx.storage.sql
        .exec<Meta>("SELECT nameplate, mailbox, token, created, scared FROM meta WHERE id = 0")
        .toArray()[0] ?? null
    );
  }

  private tombstone(): Tombstone | null {
    if (this.wiped) return null;
    return (
      this.ctx.storage.sql
        .exec<Tombstone>(
          "SELECT until, nameplate, mailbox, retire, retire_until FROM tombstone WHERE id = 0",
        )
        .toArray()[0] ?? null
    );
  }

  private sides(): Array<{ side: number; conn: string; posted: number; closed: number }> {
    return this.ctx.storage.sql
      .exec<{ side: number; conn: string; posted: number; closed: number }>(
        "SELECT side, conn, posted, closed FROM sides ORDER BY side",
      )
      .toArray();
  }

  private socketOf(side: number): WebSocket | null {
    for (const ws of this.ctx.getWebSockets()) {
      const a = ws.deserializeAttachment() as Attachment | null;
      if (ws.readyState === OPEN && a && !a.ended && a.side === side) return ws;
    }
    return null;
  }

  private directory() {
    return this.env.DIRECTORY.getByName("directory");
  }

  /** Reject an incoming upgrade without accepting it into hibernation. */
  private rejectUpgrade(reason: string): Response {
    const pair = new WebSocketPair();
    const [client, socket] = [pair[0], pair[1]];
    socket.accept();
    try {
      socket.send(server.error(reason));
      socket.close(1000, "refused");
    } catch {
      // Already gone.
    }
    return new Response(null, { status: 101, webSocket: client });
  }

  /** Mark a hibernated socket as ended and close it, so pipelined frames
   * arriving before the closing handshake completes are ignored (#768). */
  private shut(ws: WebSocket, code: number, reason: string): void {
    try {
      const a = ws.deserializeAttachment() as Attachment | null;
      if (a && !a.ended && ws.readyState === OPEN) {
        ws.serializeAttachment({ ...a, ended: true } satisfies Attachment);
      }
      ws.close(code, reason);
    } catch {
      // Already gone.
    }
  }

  /** The Worker forwards the WebSocket upgrade here, with the nameplate's
   * record from the directory in trusted headers. */
  async fetch(request: Request): Promise<Response> {
    const now = Date.now();
    if (this.finished || this.tombstone() !== null) {
      return this.rejectUpgrade("unknown nameplate");
    }
    let meta = this.meta();
    if (!meta) {
      const nameplate = Number(request.headers.get("x-td-nameplate"));
      const mailbox = request.headers.get("x-td-mailbox") ?? "";
      const token = request.headers.get("x-td-token") ?? "";
      const created = Number(request.headers.get("x-td-created"));
      if (!Number.isInteger(nameplate) || !mailbox || !token || !Number.isFinite(created)) {
        return new Response("bad forward", { status: 500 });
      }
      // Reject a stale forwarded lookup that raced past expiry (#768).
      if (now >= created + LIMITS.mailboxTtl) {
        return this.rejectUpgrade("mailbox expired");
      }
      this.ctx.storage.sql.exec(
        "INSERT INTO meta (id, nameplate, mailbox, token, created) VALUES (0, ?, ?, ?, ?)",
        nameplate,
        mailbox,
        token,
        created,
      );
      meta = { nameplate, mailbox, token, created, scared: 0 };
      await this.ctx.storage.setAlarm(created + LIMITS.unclaimedTtl);
    }
    const all = this.ctx.getWebSockets();
    const lingering = all.filter((ws) => {
      if (ws.readyState !== OPEN) return true;
      const a = ws.deserializeAttachment() as Attachment | null;
      return Boolean(a?.ended);
    }).length;
    const lingeringCap = this.sides().length < 2 ? MAX_LINGERING : MAX_LINGERING_FULL;
    if (lingering >= lingeringCap) {
      return this.rejectUpgrade("mailbox busy");
    }
    const waiting = all
      .map((ws) => ({ ws, a: ws.deserializeAttachment() as Attachment | null }))
      .filter(({ ws, a }) => ws.readyState === OPEN && a !== null && !a.ended && a.side === null)
      .sort((x, y) => (x.a?.opened ?? 0) - (y.a?.opened ?? 0));
    for (const { ws: old } of waiting.slice(0, Math.max(0, waiting.length - MAX_UNCLAIMED + 1))) {
      this.shut(old, 1000, "replaced");
    }
    const pair = new WebSocketPair();
    const [client, socket] = [pair[0], pair[1]];
    const attachment: Attachment = { conn: hex(randomBytes(8)), side: null, opened: now };
    this.ctx.acceptWebSocket(socket);
    socket.serializeAttachment(attachment);
    await this.wakeBy(now + CLAIM_TIMEOUT);
    return new Response(null, { status: 101, webSocket: client });
  }

  /** Make sure the alarm runs by `when` (it may already run earlier). */
  private async wakeBy(when: number): Promise<void> {
    const at = await this.ctx.storage.getAlarm();
    if (at === null || at > when) await this.ctx.storage.setAlarm(when);
  }

  /** Close connections that have not claimed a side in time; returns when
   * the next one would be due, if any. */
  private closeIdle(now: number): number | null {
    let next: number | null = null;
    for (const ws of this.ctx.getWebSockets()) {
      const a = ws.deserializeAttachment() as Attachment | null;
      if (ws.readyState !== OPEN || !a || a.ended || a.side !== null) continue;
      // A connection from before this field existed is due at once.
      const due = (a.opened ?? 0) + CLAIM_TIMEOUT;
      if (due <= now) {
        this.shut(ws, 1000, "claim timeout");
      } else if (next === null || due < next) {
        next = due;
      }
    }
    return next;
  }

  private async refuse(ws: WebSocket, reason: string): Promise<void> {
    const a = ws.deserializeAttachment() as Attachment | null;
    try {
      if (ws.readyState === OPEN && !a?.ended) {
        ws.send(server.error(reason));
      }
    } catch {
      // Already gone.
    }
    this.shut(ws, 1000, "refused");
    // A claimed side that broke the protocol leaves immediately instead of
    // waiting for a client TCP close that may never arrive (#768).
    if (a && a.side !== null) {
      await this.leave(a.side, "lonely");
    }
  }

  async webSocketMessage(ws: WebSocket, data: ArrayBuffer | string): Promise<void> {
    // Ignore frames arriving on a socket this object already ended (#768).
    const att = ws.deserializeAttachment() as Attachment | null;
    if (ws.readyState !== OPEN || !att || att.ended) return;
    if (typeof data === "string") return this.refuse(ws, "malformed message");
    const bytes = ArrayBuffer.isView(data)
      ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength)
      : new Uint8Array(data);
    if (bytes.byteLength > MAX_CLIENT_MESSAGE) return this.refuse(ws, "malformed message");
    let msg;
    try {
      msg = decodeClient(bytes);
    } catch {
      return this.refuse(ws, "malformed message");
    }
    try {
      switch (msg.type) {
        case "allocate":
          throw new Refusal("allocate on /v0/allocate");
        case "claim":
          return await this.claim(ws, msg.nameplate, msg.token);
        case "add":
          return await this.add(ws, msg.phase, msg.body);
        case "close": {
          const a = ws.deserializeAttachment() as Attachment;
          if (a.side === null) throw new Refusal("claim first");
          this.shut(ws, 1000, "closed");
          await this.leave(a.side, msg.mood);
          return;
        }
      }
    } catch (e) {
      if (e instanceof Refusal) return this.refuse(ws, e.message);
      throw e;
    }
  }

  private async claim(ws: WebSocket, nameplate: number, token: Uint8Array | null): Promise<void> {
    const a = ws.deserializeAttachment() as Attachment;
    const meta = this.meta();
    if (!meta) throw new Refusal("unknown nameplate");
    if (a.side !== null || meta.nameplate !== nameplate) {
      throw new Refusal("claim the mailbox of this address once");
    }
    const sides = this.sides();
    if (sides.length >= 2) throw new Refusal("nameplate full");
    if (sides.length === 0 && !(token && sameBytes(token, unhex(meta.token)))) {
      // The allocator always claims first, with its token; anyone else
      // claiming an empty nameplate is guessing.
      throw new Refusal("unknown nameplate");
    }
    const side = sides.length;
    const sql = this.ctx.storage.sql;
    sql.exec("INSERT INTO sides (side, conn) VALUES (?, ?)", side, a.conn);
    ws.serializeAttachment({ ...a, side } satisfies Attachment);
    ws.send(server.claimed(unhex(meta.mailbox)));
    // Hand over anything the other side posted before we came.
    const pending = sql
      .exec<{ id: number; phase: string; body: ArrayBuffer }>(
        "SELECT id, phase, body FROM pending WHERE from_side != ? ORDER BY id",
        side,
      )
      .toArray();
    for (const p of pending) ws.send(server.message(p.phase, new Uint8Array(p.body)));
    sql.exec("DELETE FROM pending WHERE from_side != ?", side);
    if (side === 1) {
      await withRetry(() => this.directory().markFull(meta.nameplate, meta.mailbox));
      // The mailbox may have finished while awaiting markFull (#768).
      if (this.finished || !this.meta()) return;
      await this.ctx.storage.setAlarm(meta.created + LIMITS.mailboxTtl);
      // Still owed: the claim deadline of any connection that has not claimed.
      const idle = this.closeIdle(Date.now());
      if (idle !== null) await this.wakeBy(idle);
    }
  }

  private async add(ws: WebSocket, phase: string, body: Uint8Array): Promise<void> {
    const a = ws.deserializeAttachment() as Attachment;
    if (a.side === null) throw new Refusal("claim first");
    const sql = this.ctx.storage.sql;
    const me = this.sides().find((s) => s.side === a.side);
    if (!me) throw new Refusal("claim first");
    if (me.closed) throw new Refusal("mailbox closed");
    if (me.posted + 1 > MAX_MESSAGES_PER_SIDE) throw new Refusal("too many messages");
    sql.exec("UPDATE sides SET posted = posted + 1 WHERE side = ?", a.side);
    const other = 1 - a.side;
    const peer = this.sides().find((s) => s.side === other);
    const peerWs = peer && !peer.closed ? this.socketOf(other) : null;
    if (peerWs) {
      try {
        peerWs.send(server.message(phase, body));
      } catch {
        // A vanished peer must not stall us.
      }
      return;
    }
    const totals = sql
      .exec<{ c: number; b: number }>(
        "SELECT count(*) AS c, coalesce(sum(length(body)), 0) AS b FROM pending",
      )
      .one();
    if (totals.c >= MAX_PENDING_MESSAGES || totals.b + body.length > MAX_PENDING_BYTES) {
      throw new Refusal("mailbox full");
    }
    sql.exec(
      "INSERT INTO pending (from_side, phase, body) VALUES (?, ?, ?)",
      a.side,
      phase,
      body,
    );
  }

  /** A side leaves, explicitly or by disconnecting. */
  private async leave(side: number, mood: Mood): Promise<void> {
    const meta = this.meta();
    if (!meta) return;
    const sql = this.ctx.storage.sql;
    const sides = this.sides();
    const me = sides.find((s) => s.side === side);
    if (!me || me.closed) return;
    sql.exec("UPDATE sides SET closed = 1 WHERE side = ?", side);
    const other = sides.find((s) => s.side !== side);
    if (other && !other.closed) {
      const peerWs = this.socketOf(other.side);
      try {
        peerWs?.send(server.peerClosed(mood));
      } catch {
        // Gone already.
      }
    }
    // A scary close only counts when two sides really exchanged messages;
    // otherwise anyone could retire nameplates at will.
    const exchanged = sides.length === 2 && sides.every((s) => s.posted > 0);
    const scary = mood === "scary" && exchanged;
    const allClosed = !other || other.closed;
    if (scary || allClosed) sql.exec("DELETE FROM pending");
    if (scary) {
      sql.exec("UPDATE meta SET scared = 1 WHERE id = 0");
      this.retired = true;
      await this.release(meta, true);
    }
    if (allClosed) await this.finish(meta, null);
  }

  private async release(meta: Meta, retire: boolean): Promise<boolean> {
    const sql = this.ctx.storage.sql;
    const done = sql
      .exec<{ released: number; scared: number }>("SELECT released, scared FROM meta WHERE id = 0")
      .toArray()[0];
    if (!done || done.released) return true;
    const shouldRetire = retire || this.retired || meta.scared === 1 || done.scared === 1;
    const outcome = await withRetry(() =>
      this.directory().release(meta.nameplate, meta.mailbox, shouldRetire),
    );
    if (!outcome.ok) return false;
    if (this.meta()) {
      sql.exec("UPDATE meta SET released = 1 WHERE id = 0");
    }
    return true;
  }

  /** Tell everyone still here, close their sockets, release the nameplate
   * and erase every trace of the mailbox. A PII-free tombstone stays until
   * `mailboxTtl` so a racing upgrade cannot resurrect a finished mailbox;
   * if a scary retirement could not reach Directory, the tombstone carries
   * `(nameplate, mailbox, retire=1)` until the tombstone alarm delivers it. */
  private async finish(meta: Meta, reason: string | null): Promise<void> {
    if (this.finished) return;
    this.finished = true;
    for (const ws of this.ctx.getWebSockets()) {
      try {
        const a = ws.deserializeAttachment() as Attachment | null;
        if (reason && ws.readyState === OPEN && !a?.ended) ws.send(server.error(reason));
      } catch {
        // Gone already.
      }
      this.shut(ws, 1000, reason ?? "closed");
    }
    const shouldRetire = this.retired || meta.scared === 1;
    const released = await this.release(meta, shouldRetire);
    const retryRetire = !released && shouldRetire;
    await this.ctx.storage.deleteAlarm();
    await this.ctx.storage.deleteAll();
    const now = Date.now();
    const until = meta.created + LIMITS.mailboxTtl;
    if (now < until || retryRetire) {
      this.schema();
      const retireUntil = retryRetire ? now + RETIRE_RETRY_BUDGET : null;
      this.ctx.storage.sql.exec(
        "INSERT INTO tombstone (id, until, nameplate, mailbox, retire, retire_until) VALUES (0, ?, ?, ?, ?, ?)",
        until,
        retryRetire ? meta.nameplate : null,
        retryRetire ? meta.mailbox : null,
        retryRetire ? 1 : 0,
        retireUntil,
      );
      await this.ctx.storage.setAlarm(
        retireUntil !== null ? Math.min(retireUntil, now + RETIRE_RETRY_DELAY) : until,
      );
    } else {
      this.wiped = true;
    }
  }

  async webSocketClose(ws: WebSocket): Promise<void> {
    const a = ws.deserializeAttachment() as Attachment | null;
    // A client that disappears without CLOSE counts as a lonely close.
    if (a && a.side !== null) await this.leave(a.side, "lonely");
  }

  async webSocketError(ws: WebSocket): Promise<void> {
    await this.webSocketClose(ws);
  }

  async alarm(): Promise<void> {
    const now = Date.now();
    const meta = this.meta();
    if (!meta) {
      const tomb = this.tombstone();
      if (!tomb) return;
      if (tomb.retire === 1 && tomb.nameplate !== null && tomb.mailbox !== null) {
        const { nameplate, mailbox } = tomb;
        const retireDeadline = tomb.retire_until ?? tomb.until;
        const outcome = await withRetry(() => this.directory().release(nameplate, mailbox, true));
        if (outcome.ok) {
          this.ctx.storage.sql.exec(
            "UPDATE tombstone SET nameplate = NULL, mailbox = NULL, retire = 0, retire_until = NULL WHERE id = 0",
          );
        } else if (now < retireDeadline) {
          await this.ctx.storage.setAlarm(Math.min(retireDeadline, now + RETIRE_RETRY_DELAY));
          return;
        } else if (now < tomb.until) {
          this.ctx.storage.sql.exec(
            "UPDATE tombstone SET nameplate = NULL, mailbox = NULL, retire = 0, retire_until = NULL WHERE id = 0",
          );
        }
      }
      if (now >= tomb.until) {
        this.finished = true;
        this.wiped = true;
        await this.ctx.storage.deleteAll();
        await this.ctx.storage.deleteAlarm();
      } else {
        await this.ctx.storage.setAlarm(tomb.until);
      }
      return;
    }
    const full = this.sides().length >= 2;
    const deadline = meta.created + (full ? LIMITS.mailboxTtl : LIMITS.unclaimedTtl);
    if (now >= deadline) {
      await this.finish(meta, "mailbox expired");
      return;
    }
    const idle = this.closeIdle(now);
    await this.ctx.storage.setAlarm(idle !== null && idle < deadline ? idle : deadline);
  }
}
