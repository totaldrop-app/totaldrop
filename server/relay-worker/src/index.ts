// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// TotalDrop relay on Cloudflare Workers (spec section 6, "Relay").
//
//   wss://relay.totaldrop.app/v0/relay/<key A>-<key B>
//
// The two single-use endpoint keys of a transfer name one Pair object. Both
// devices connect to it, prove their key by signing a challenge, and the
// object passes the encrypted QUIC datagrams between them. The wire format
// is the one in crates/totaldrop-proto/src/relay.rs. Address discovery is not
// here: clients use a STUN server for that.
//
// The Worker keeps no state and logs nothing.

import { Pair, parsePairName } from "./pair";

export { Pair };

export interface Env {
  PAIR: DurableObjectNamespace<Pair>;
  /** Overrides of the 32 GiB / 6 h pair limits (used in local tests via
   * `wrangler dev --var` and reserved for activating ADR 0027's 2 GiB / 2 h
   * hosted cap in `wrangler.jsonc` once a pre-flight client release ships). */
  SESSION_BYTES?: string;
  SESSION_TIME_MS?: string;
}

const PREFIX = "/v0/relay/";

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    const upgrade = request.headers.get("Upgrade")?.toLowerCase() === "websocket";
    if (request.method !== "GET") return new Response(null, { status: 405 });
    // A web page's WebSocket always carries Origin; the apps and the
    // command line never send it (#450).
    if (upgrade && request.headers.has("Origin")) {
      return new Response("browsers are not served\n", { status: 403 });
    }
    if (!url.pathname.startsWith(PREFIX)) {
      return new Response("TotalDrop relay", { status: upgrade ? 404 : 200 });
    }
    const name = url.pathname.slice(PREFIX.length);
    if (!upgrade) return new Response(null, { status: 400 });
    if (!parsePairName(name)) return new Response("not found\n", { status: 404 });
    return env.PAIR.getByName(name).fetch(request);
  },
} satisfies ExportedHandler<Env>;
