// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Unit tests for src/mailbox.ts (#768): tombstone blocking and scary
// retirement retry across hibernation/alarm, stale-forward rejection,
// refuse() leaving a claimed side, and the ended guard against pipelined
// frames. Run with `npm test` (node --test).

import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { DatabaseSync, type SQLInputValue } from "node:sqlite";
import { after, test } from "node:test";

import { decodeMap, encodeMap } from "../src/cbor.ts";

// Provide a minimal `cloudflare:workers` shim and extensionless `.ts`
// resolution so `src/mailbox.ts` can be imported directly under Node.
const hooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "cloudflare:workers") {
      return { url: "data:text/javascript,export class DurableObject { constructor(ctx, env) { this.ctx = ctx; this.env = env; } }", shortCircuit: true };
    }
    if (specifier.startsWith(".") && !specifier.endsWith(".ts") && context.parentURL?.includes("/src/")) {
      return nextResolve(`${specifier}.ts`, context);
    }
    return nextResolve(specifier, context);
  },
});

const OPEN = 1;
const CLOSING = 2;
const CLOSED = 3;

class FakeWebSocket {
  readyState = OPEN;
  accepted = false;
  received: Uint8Array[] = [];
  closed: { code: number; reason: string } | null = null;
  lingerOpen = false;
  private attachment: unknown = null;
  peer?: FakeWebSocket;

  accept(): void {
    this.accepted = true;
  }

  send(data: Uint8Array | ArrayBuffer | string): void {
    if (this.readyState !== OPEN) throw new Error("socket not open");
    const copy =
      typeof data === "string"
        ? new TextEncoder().encode(data)
        : data instanceof Uint8Array
          ? new Uint8Array(data)
          : new Uint8Array(data);
    this.peer?.received.push(copy);
  }

  close(code = 1000, reason = ""): void {
    this.closed = { code, reason };
    if (!this.lingerOpen) {
      this.readyState = CLOSED;
    }
  }

  serializeAttachment(value: unknown): void {
    this.attachment = structuredClone(value);
  }

  deserializeAttachment(): unknown {
    return structuredClone(this.attachment);
  }
}

class FakeWebSocketPair {
  0: FakeWebSocket;
  1: FakeWebSocket;
  constructor() {
    const client = new FakeWebSocket();
    const server = new FakeWebSocket();
    client.peer = server;
    server.peer = client;
    this[0] = client;
    this[1] = server;
  }
}

const RealResponse = globalThis.Response;
const prevWebSocketPair = (globalThis as Record<string, unknown>).WebSocketPair;

class UpgradeResponse {
  readonly status: number;
  readonly webSocket?: FakeWebSocket;
  constructor(status: number, webSocket?: FakeWebSocket) {
    this.status = status;
    this.webSocket = webSocket;
  }
}

function PatchedResponse(
  body?: ConstructorParameters<typeof RealResponse>[0],
  init?: ConstructorParameters<typeof RealResponse>[1] & { webSocket?: FakeWebSocket },
) {
  if (init?.status === 101) {
    return new UpgradeResponse(101, init.webSocket);
  }
  return new RealResponse(body, init);
}

(globalThis as Record<string, unknown>).WebSocketPair = FakeWebSocketPair;
(globalThis as Record<string, unknown>).Response = PatchedResponse;

after(() => {
  hooks.deregister();
  (globalThis as Record<string, unknown>).Response = RealResponse;
  if (prevWebSocketPair === undefined) {
    delete (globalThis as Record<string, unknown>).WebSocketPair;
  } else {
    (globalThis as Record<string, unknown>).WebSocketPair = prevWebSocketPair;
  }
});

interface MailboxInstance {
  fetch(request: Request): Promise<UpgradeResponse | Response>;
  webSocketMessage(ws: FakeWebSocket, data: ArrayBuffer | string): Promise<void>;
  webSocketClose(ws: FakeWebSocket): Promise<void>;
  alarm(): Promise<void>;
}

type MailboxCtor = new (ctx: FakeCtx, env: FakeEnv) => MailboxInstance;

const mailboxUrl = new URL("../src/mailbox.ts", import.meta.url).href;
const { Mailbox } = (await import(mailboxUrl)) as { Mailbox: MailboxCtor };

class FakeSql {
  db = new DatabaseSync(":memory:");

  reset(): void {
    this.db.close();
    this.db = new DatabaseSync(":memory:");
  }

  exec<T = Record<string, unknown>>(query: string, ...params: unknown[]): {
    toArray(): T[];
    one(): T;
  } {
    const trimmed = query.trim();
    if (params.length === 0 && trimmed.includes(";") && /^CREATE\s/i.test(trimmed)) {
      this.db.exec(query);
      return {
        toArray: () => [],
        one: () => undefined as T,
      };
    }
    const stmt = this.db.prepare(query);
    const sqlParams = params as SQLInputValue[];
    if (/^(SELECT|PRAGMA)\b/i.test(trimmed) || /\bRETURNING\b/i.test(trimmed)) {
      const raw = stmt.all(...sqlParams) as Record<string, unknown>[];
      const rows = raw.map((row) => {
        const out: Record<string, unknown> = {};
        for (const [k, v] of Object.entries(row)) {
          out[k] = v instanceof Uint8Array ? v.slice().buffer : v;
        }
        return out as T;
      });
      return {
        toArray: () => rows,
        one: () => rows[0] as T,
      };
    }
    stmt.run(...sqlParams);
    return {
      toArray: () => [],
      one: () => undefined as T,
    };
  }
}

interface FakeCtx {
  storage: {
    sql: FakeSql;
    alarm: number | null;
    getAlarm(): Promise<number | null>;
    setAlarm(at: number): Promise<void>;
    deleteAlarm(): Promise<void>;
    deleteAll(): Promise<void>;
  };
  sockets: FakeWebSocket[];
  blockConcurrencyWhile<T>(fn: () => Promise<T>): Promise<T>;
  acceptWebSocket(ws: FakeWebSocket): void;
  getWebSockets(): FakeWebSocket[];
}

interface ReleaseCall {
  nameplate: number;
  mailbox: string;
  retire: boolean;
}

interface FakeDirectory {
  markFullCalls: Array<{ nameplate: number; mailbox: string }>;
  releaseCalls: ReleaseCall[];
  failRelease: boolean;
  markFull(nameplate: number, mailbox: string): Promise<void>;
  release(nameplate: number, mailbox: string, retire: boolean): Promise<void>;
}

interface FakeEnv {
  DIRECTORY: {
    getByName(name: string): FakeDirectory;
  };
}

function makeHarness() {
  const sql = new FakeSql();
  const storage = {
    sql,
    alarm: null as number | null,
    async getAlarm() {
      return storage.alarm;
    },
    async setAlarm(at: number) {
      storage.alarm = at;
    },
    async deleteAlarm() {
      storage.alarm = null;
    },
    async deleteAll() {
      sql.reset();
    },
  };
  const sockets: FakeWebSocket[] = [];
  const ctx: FakeCtx = {
    storage,
    sockets,
    blockConcurrencyWhile(fn) {
      return fn();
    },
    acceptWebSocket(ws) {
      ws.accepted = true;
      sockets.push(ws);
    },
    getWebSockets() {
      return sockets.filter((ws) => ws.readyState !== CLOSED);
    },
  };
  const directory: FakeDirectory = {
    markFullCalls: [],
    releaseCalls: [],
    failRelease: false,
    async markFull(nameplate, mailbox) {
      directory.markFullCalls.push({ nameplate, mailbox });
    },
    async release(nameplate, mailbox, retire) {
      directory.releaseCalls.push({ nameplate, mailbox, retire });
      if (directory.failRelease) {
        // Marked overloaded so withRetry returns immediately without sleeping.
        throw Object.assign(new Error("directory overloaded"), { overloaded: true });
      }
    },
  };
  const env: FakeEnv = {
    DIRECTORY: {
      getByName: () => directory,
    },
  };
  return { ctx, env, directory, sql, storage, newIsolate: () => new Mailbox(ctx, env) };
}

const TOKEN_BYTES = new Uint8Array([
  0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
]);
const TOKEN_HEX = Array.from(TOKEN_BYTES, (b) => b.toString(16).padStart(2, "0")).join("");
const MAILBOX_HEX = "ffeeddccbbaa99887766554433221100";

function forwardRequest(created: number, nameplate = 7): Request {
  return new Request("https://mailbox.internal/", {
    headers: {
      Upgrade: "websocket",
      "x-td-nameplate": String(nameplate),
      "x-td-mailbox": MAILBOX_HEX,
      "x-td-token": TOKEN_HEX,
      "x-td-created": String(created),
    },
  });
}

function toArrayBuffer(u: Uint8Array): ArrayBuffer {
  return u.slice().buffer;
}

function decodeServerFrames(client: FakeWebSocket): Array<Map<number, unknown>> {
  return client.received.map((raw) => {
    const m = decodeMap(raw);
    const out = new Map<number, unknown>();
    for (const [k, v] of m) out.set(k, v.kind === "text" || v.kind === "bytes" ? v.value : v);
    return out;
  });
}

function claimFrame(nameplate: number, token?: Uint8Array): ArrayBuffer {
  const entries: Array<[number, string | number | Uint8Array]> = [
    [0, "claim"],
    [1, nameplate],
  ];
  if (token) entries.push([2, token]);
  return toArrayBuffer(encodeMap(entries));
}

function addFrame(phase: string, body: Uint8Array): ArrayBuffer {
  return toArrayBuffer(
    encodeMap([
      [0, "add"],
      [1, phase],
      [2, body],
    ]),
  );
}

function closeFrame(mood: "happy" | "lonely" | "scary"): ArrayBuffer {
  return toArrayBuffer(
    encodeMap([
      [0, "close"],
      [1, mood],
    ]),
  );
}

async function openSocket(mb: MailboxInstance, created: number, nameplate = 7) {
  const res = (await mb.fetch(forwardRequest(created, nameplate))) as UpgradeResponse;
  assert.equal(res.status, 101);
  const client = res.webSocket!;
  const server = client.peer!;
  return { client, server };
}

test("stale forwarded lookup past mailboxTtl is refused without creating meta (#768)", async () => {
  const h = makeHarness();
  const mb = h.newIsolate();
  const staleCreated = Date.now() - 60 * 60_000 - 1;

  const { client } = await openSocket(mb, staleCreated);
  const frames = decodeServerFrames(client);
  assert.equal(frames.length, 1);
  assert.equal(frames[0]?.get(0), "error");
  assert.equal(frames[0]?.get(1), "mailbox expired");
  assert.equal(h.sql.exec("SELECT * FROM meta").toArray().length, 0);
  assert.equal(h.ctx.getWebSockets().length, 0);
});

test("tombstone blocks zombie re-init after finish() even in a fresh isolate (#768)", async () => {
  const h = makeHarness();
  const mb = h.newIsolate();
  const created = Date.now();

  const { server: s0 } = await openSocket(mb, created);
  await mb.webSocketMessage(s0, claimFrame(7, TOKEN_BYTES));
  await mb.webSocketMessage(s0, closeFrame("happy"));

  // Tombstone must exist with no nameplate/mailbox retained on a clean finish.
  const tomb = h.sql
    .exec<{ until: number; nameplate: number | null; mailbox: string | null; retire: number }>(
      "SELECT until, nameplate, mailbox, retire FROM tombstone WHERE id = 0",
    )
    .toArray();
  assert.equal(tomb.length, 1);
  assert.equal(tomb[0]?.retire, 0);
  assert.equal(tomb[0]?.nameplate, null);
  assert.equal(tomb[0]?.mailbox, null);

  // Even after hibernation (fresh isolate), a racing upgrade is rejected and cannot resurrect meta.
  const restarted = h.newIsolate();
  const { client: lateClient } = await openSocket(restarted, created);
  const frames = decodeServerFrames(lateClient);
  assert.equal(frames[0]?.get(0), "error");
  assert.equal(frames[0]?.get(1), "unknown nameplate");
  assert.equal(h.sql.exec("SELECT * FROM meta").toArray().length, 0);
});

test("failed scary retirement persists across hibernation and retries from tombstone alarm (#768)", async () => {
  const h = makeHarness();
  const realNow = Date.now;
  let clock = 1_700_000_000_000;
  Date.now = () => clock;
  try {
    const mb = h.newIsolate();
    const { server: s0 } = await openSocket(mb, clock);
    const { server: s1 } = await openSocket(mb, clock);

    await mb.webSocketMessage(s0, claimFrame(7, TOKEN_BYTES));
    await mb.webSocketMessage(s1, claimFrame(7));
    // Both sides post so a scary close counts toward attack-wave retirement.
    await mb.webSocketMessage(s0, addFrame("pake", new Uint8Array([1, 2, 3])));
    await mb.webSocketMessage(s1, addFrame("pake", new Uint8Array([4, 5, 6])));

    // Simulate Directory overload during an attack wave when side 0 closes scary.
    h.directory.failRelease = true;
    await mb.webSocketMessage(s0, closeFrame("scary"));
    assert.equal(h.directory.releaseCalls.length, 1);
    assert.deepEqual(h.directory.releaseCalls[0], {
      nameplate: 7,
      mailbox: MAILBOX_HEX,
      retire: true,
    });

    // Simulate hibernation before side 1 closes: a fresh isolate loses `this.retired`,
    // so it must read `meta.scared = 1` from SQLite and still attempt retirement.
    const woken = h.newIsolate();
    await woken.webSocketMessage(s1, closeFrame("lonely"));
    assert.equal(h.directory.releaseCalls.length, 2);
    assert.equal(h.directory.releaseCalls[1]?.retire, true);

    // Tombstone must preserve `(nameplate, mailbox, retire=1)` and schedule a 30s retry alarm.
    const tombBefore = h.sql
      .exec<{ until: number; nameplate: number | null; mailbox: string | null; retire: number }>(
        "SELECT until, nameplate, mailbox, retire FROM tombstone WHERE id = 0",
      )
      .one();
    assert.equal(tombBefore.retire, 1);
    assert.equal(tombBefore.nameplate, 7);
    assert.equal(tombBefore.mailbox, MAILBOX_HEX);
    assert.equal(h.storage.alarm, clock + 30_000);

    // First alarm fires while Directory is still overloaded: reschedules another retry.
    clock += 30_000;
    await woken.alarm();
    assert.equal(h.directory.releaseCalls.length, 3);
    assert.equal(h.directory.releaseCalls[2]?.retire, true);
    assert.equal(h.storage.alarm, clock + 30_000);

    // Directory recovers before the next alarm: retry succeeds and scrubs retirement metadata.
    h.directory.failRelease = false;
    clock += 30_000;
    await woken.alarm();
    assert.equal(h.directory.releaseCalls.length, 4);
    assert.deepEqual(h.directory.releaseCalls[3], {
      nameplate: 7,
      mailbox: MAILBOX_HEX,
      retire: true,
    });
    const tombAfter = h.sql
      .exec<{ until: number; nameplate: number | null; mailbox: string | null; retire: number }>(
        "SELECT until, nameplate, mailbox, retire FROM tombstone WHERE id = 0",
      )
      .one();
    assert.equal(tombAfter.retire, 0);
    assert.equal(tombAfter.nameplate, null);
    assert.equal(tombAfter.mailbox, null);
    assert.equal(h.storage.alarm, tombAfter.until);

    // Once `until` passes, deleteAll() wipes SQLite completely (no empty tables
    // recreated) so Cloudflare can garbage-collect the single-use DO storage.
    clock = tombAfter.until;
    await woken.alarm();
    const tables = h.sql
      .exec<{ name: string }>(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
      )
      .toArray();
    assert.deepEqual(tables, []);
    assert.equal(h.storage.alarm, null);
  } finally {
    Date.now = realNow;
  }
});

test("refuse() on a claimed side notifies the peer with lonely and finishes when last (#768)", async () => {
  const h = makeHarness();
  const mb = h.newIsolate();
  const created = Date.now();

  const { client: c0, server: s0 } = await openSocket(mb, created);
  const { client: c1, server: s1 } = await openSocket(mb, created);
  await mb.webSocketMessage(s0, claimFrame(7, TOKEN_BYTES));
  await mb.webSocketMessage(s1, claimFrame(7));

  // Side 0 violates the protocol with a text frame while still claimed.
  await mb.webSocketMessage(s0, "not cbor");
  assert.equal(s0.closed?.reason, "refused");
  const c0Frames = decodeServerFrames(c0);
  assert.equal(c0Frames.at(-1)?.get(0), "error");
  assert.equal(c0Frames.at(-1)?.get(1), "malformed message");

  // Side 1 receives peer_closed("lonely") immediately without waiting for TCP FIN.
  const c1Frames = decodeServerFrames(c1);
  assert.equal(c1Frames.at(-1)?.get(0), "peer_closed");
  assert.equal(c1Frames.at(-1)?.get(1), "lonely");

  // Now side 1 also violates the protocol: mailbox finishes immediately.
  await mb.webSocketMessage(s1, "also bad");
  assert.equal(h.sql.exec("SELECT * FROM meta").toArray().length, 0);
  assert.equal(h.sql.exec("SELECT * FROM tombstone").toArray().length, 1);
  assert.equal(h.directory.releaseCalls.length, 1);
});

test("ended guard ignores pipelined frames after shut() while socket lingers (#768)", async () => {
  const h = makeHarness();
  const mb = h.newIsolate();
  const created = Date.now();

  const { server: s0 } = await openSocket(mb, created);
  const { client: c1, server: s1 } = await openSocket(mb, created);
  await mb.webSocketMessage(s0, claimFrame(7, TOKEN_BYTES));
  await mb.webSocketMessage(s1, claimFrame(7));

  // Keep s0.readyState === OPEN after close() to model pipelined frames arriving
  // before the WebSocket closing handshake completes.
  s0.lingerOpen = true;
  await mb.webSocketMessage(s0, closeFrame("happy"));
  assert.equal(s0.closed?.reason, "closed");
  assert.equal(s0.readyState, OPEN);
  const c1CountAfterClose = c1.received.length;

  // A pipelined add frame on the ended socket must be ignored completely (no forward, no error).
  await mb.webSocketMessage(s0, addFrame("extra", new Uint8Array([9, 9, 9])));
  assert.equal(c1.received.length, c1CountAfterClose);
  assert.equal(h.sql.exec("SELECT * FROM pending").toArray().length, 0);

  // Also ensure a CLOSING socket is ignored.
  s0.readyState = CLOSING;
  await mb.webSocketMessage(s0, addFrame("extra2", new Uint8Array([8, 8, 8])));
  assert.equal(c1.received.length, c1CountAfterClose);
});

test("scary retirement failing near mailboxTtl retries within RETIRE_RETRY_BUDGET and wipes on recovery (#1044)", async () => {
  const h = makeHarness();
  const realNow = Date.now;
  let clock = 1_700_000_000_000;
  Date.now = () => clock;
  try {
    const created = clock;
    const mb = h.newIsolate();
    const { server: s0 } = await openSocket(mb, created);
    const { server: s1 } = await openSocket(mb, created);
    await mb.webSocketMessage(s0, claimFrame(7, TOKEN_BYTES));
    await mb.webSocketMessage(s1, claimFrame(7));
    await mb.webSocketMessage(s0, addFrame("pake", new Uint8Array([1])));
    await mb.webSocketMessage(s1, addFrame("pake", new Uint8Array([2])));

    // Advance close to mailboxTtl so retirement retries cross tomb.until.
    clock = created + 60 * 60_000 - 10_000;
    h.directory.failRelease = true;
    await mb.webSocketMessage(s0, closeFrame("scary"));
    await mb.webSocketMessage(s1, closeFrame("lonely"));
    const tomb = h.sql
      .exec<{ until: number; retire: number; retire_until: number | null }>(
        "SELECT until, retire, retire_until FROM tombstone WHERE id = 0",
      )
      .one();
    assert.equal(tomb.until, created + 60 * 60_000);
    assert.equal(tomb.retire, 1);
    assert.equal(tomb.retire_until, clock + 10 * 60_000);
    assert.equal(h.storage.alarm, clock + 30_000);

    // Past tomb.until, Directory is still failing: keep retrying within budget.
    clock += 30_000;
    assert.ok(clock > tomb.until);
    await mb.alarm();
    assert.equal(h.storage.alarm, clock + 30_000);

    // Directory recovers past tomb.until: retire succeeds and DO wipes immediately.
    h.directory.failRelease = false;
    clock += 30_000;
    await mb.alarm();
    const tables = h.sql
      .exec<{ name: string }>(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
      )
      .toArray();
    assert.deepEqual(tables, []);
    assert.equal(h.storage.alarm, null);
  } finally {
    Date.now = realNow;
  }
});

test("permanent Directory failure stops retrying after RETIRE_RETRY_BUDGET and wipes DO (#1044)", async () => {
  const h = makeHarness();
  const realNow = Date.now;
  let clock = 1_700_000_000_000;
  Date.now = () => clock;
  try {
    const created = clock;
    const mb = h.newIsolate();
    const { server: s0 } = await openSocket(mb, created);
    const { server: s1 } = await openSocket(mb, created);
    await mb.webSocketMessage(s0, claimFrame(7, TOKEN_BYTES));
    await mb.webSocketMessage(s1, claimFrame(7));
    await mb.webSocketMessage(s0, addFrame("pake", new Uint8Array([1])));
    await mb.webSocketMessage(s1, addFrame("pake", new Uint8Array([2])));

    // Permanent failure when mailbox ends right at mailboxTtl.
    clock = created + 60 * 60_000;
    h.directory.failRelease = true;
    await mb.webSocketMessage(s0, closeFrame("scary"));
    await mb.webSocketMessage(s1, closeFrame("lonely"));
    const retireUntil = clock + 10 * 60_000;
    assert.equal(h.storage.alarm, clock + 30_000);

    // Retry before deadline stays scheduled.
    clock = retireUntil - 10_000;
    await mb.alarm();
    assert.equal(h.storage.alarm, retireUntil);

    // Once RETIRE_RETRY_BUDGET expires, DO stops retrying and wipes completely.
    clock = retireUntil;
    await mb.alarm();
    const tables = h.sql
      .exec<{ name: string }>(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
      )
      .toArray();
    assert.deepEqual(tables, []);
    assert.equal(h.storage.alarm, null);
  } finally {
    Date.now = realNow;
  }
});

test("legacy tombstone migrates retire_until and falls back to tomb.until when NULL (#1044)", async () => {
  const h = makeHarness();
  const realNow = Date.now;
  let clock = 1_700_000_000_000;
  Date.now = () => clock;
  try {
    // Seed a pre-retire_until tombstone schema (with nameplate, mailbox, retire).
    h.sql.exec(`
      CREATE TABLE tombstone (
        id INTEGER PRIMARY KEY CHECK (id = 0),
        until INTEGER NOT NULL,
        nameplate INTEGER,
        mailbox TEXT,
        retire INTEGER NOT NULL DEFAULT 0
      );
    `);
    const until = clock + 5 * 60_000;
    h.sql.exec(
      "INSERT INTO tombstone (id, until, nameplate, mailbox, retire) VALUES (0, ?, ?, ?, 1)",
      until,
      7,
      MAILBOX_HEX,
    );

    const mb = h.newIsolate();
    const cols = new Set(
      h.sql
        .exec<{ name: string }>("PRAGMA table_info(tombstone)")
        .toArray()
        .map((c) => c.name),
    );
    assert.ok(cols.has("retire_until"));
    assert.equal(
      h.sql
        .exec<{ retire_until: number | null }>("SELECT retire_until FROM tombstone WHERE id = 0")
        .one().retire_until,
      null,
    );

    // While Directory fails before tomb.until, retries continue against tomb.until fallback.
    h.directory.failRelease = true;
    await mb.alarm();
    assert.equal(h.directory.releaseCalls.length, 1);
    assert.equal(h.storage.alarm, clock + 30_000);

    // Once tomb.until arrives, NULL retire_until falls back to tomb.until and wipes DO.
    clock = until;
    await mb.alarm();
    assert.equal(h.directory.releaseCalls.length, 2);
    const tables = h.sql
      .exec<{ name: string }>(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
      )
      .toArray();
    assert.deepEqual(tables, []);
    assert.equal(h.storage.alarm, null);
  } finally {
    Date.now = realNow;
  }
});

test("retry-budget exhaustion before tomb.until clears retirement metadata while keeping tombstone (#1044)", async () => {
  const h = makeHarness();
  const realNow = Date.now;
  let clock = 1_700_000_000_000;
  Date.now = () => clock;
  try {
    const created = clock;
    const mb = h.newIsolate();
    const { server: s0 } = await openSocket(mb, created);
    const { server: s1 } = await openSocket(mb, created);
    await mb.webSocketMessage(s0, claimFrame(7, TOKEN_BYTES));
    await mb.webSocketMessage(s1, claimFrame(7));
    await mb.webSocketMessage(s0, addFrame("pake", new Uint8Array([1])));
    await mb.webSocketMessage(s1, addFrame("pake", new Uint8Array([2])));

    // Fail scary retirement early so retire_until expires long before tomb.until.
    clock = created + 60_000;
    h.directory.failRelease = true;
    await mb.webSocketMessage(s0, closeFrame("scary"));
    await mb.webSocketMessage(s1, closeFrame("lonely"));
    const tombBefore = h.sql
      .exec<{ until: number; retire: number; retire_until: number | null }>(
        "SELECT until, retire, retire_until FROM tombstone WHERE id = 0",
      )
      .one();
    assert.equal(tombBefore.retire, 1);
    assert.ok(tombBefore.retire_until !== null && tombBefore.retire_until < tombBefore.until);

    clock = tombBefore.retire_until!;
    await mb.alarm();

    const tombAfter = h.sql
      .exec<{
        until: number;
        nameplate: number | null;
        mailbox: string | null;
        retire: number;
        retire_until: number | null;
      }>("SELECT until, nameplate, mailbox, retire, retire_until FROM tombstone WHERE id = 0")
      .one();
    assert.equal(tombAfter.until, tombBefore.until);
    assert.equal(tombAfter.nameplate, null);
    assert.equal(tombAfter.mailbox, null);
    assert.equal(tombAfter.retire, 0);
    assert.equal(tombAfter.retire_until, null);
    assert.equal(h.storage.alarm, tombBefore.until);

    // Tombstone still wipes completely once tomb.until passes.
    clock = tombBefore.until;
    await mb.alarm();
    const tables = h.sql
      .exec<{ name: string }>(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
      )
      .toArray();
    assert.deepEqual(tables, []);
    assert.equal(h.storage.alarm, null);
  } finally {
    Date.now = realNow;
  }
});
