// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Relay datagram frame validation (protocol note 20, matching
// `totaldrop_proto::relay::parse_frame`). Kept free of Workers-only APIs so
// Node's test runner can load it directly.

/** Largest single UDP datagram carried inside a relay WebSocket frame
 * (`totaldrop_proto::relay::MAX_DATAGRAM`). */
export const MAX_DATAGRAM = 9_000;

/** Size in bytes of the leading endpoint public key in every frame. */
export const KEY_LENGTH = 32;

/** Whether `m` is a well-formed `key (32) || (u16be len || datagram)+`
 * relay frame with at least one datagram, every datagram in `1..=MAX_DATAGRAM`,
 * and no trailing bytes (#768). */
export function validDatagramFrame(m: Uint8Array): boolean {
  if (m.length <= KEY_LENGTH + 2) return false;
  let offset = KEY_LENGTH;
  let count = 0;
  while (offset < m.length) {
    if (offset + 2 > m.length) return false;
    const len = ((m[offset]! << 8) | m[offset + 1]!) >>> 0;
    offset += 2;
    if (len === 0 || len > MAX_DATAGRAM || offset + len > m.length) return false;
    offset += len;
    count++;
  }
  return count > 0;
}
