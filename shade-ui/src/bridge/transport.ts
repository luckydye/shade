/**
 * Bridge transport abstraction.
 *
 * The consumer of shade-ui (`shade-web/src/main.tsx`) installs a `Transport`
 * that carries the unified message protocol — `MutationRequest`,
 * `ReadRequest`, and `ChannelMessage` — to and from the engine worker.
 */

import type { Transport } from "../types";

let _transport: Transport | null = null;

export function setTransport(transport: Transport): void {
  _transport = transport;
}

export function getTransport(): Transport {
  if (!_transport) {
    throw new Error("bridge transport not installed");
  }
  return _transport;
}
