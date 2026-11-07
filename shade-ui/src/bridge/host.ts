/**
 * Host-thread capabilities that can't be carried over the message transport:
 * DOM APIs that require a user gesture (file pickers), browser directory
 * handles, the library-listing cache, thumbnail sources, and the image
 * lifecycle calls that run on the consumer's main thread.
 *
 * `HostHooks` is the single surface where shade-ui exposes these to the
 * consumer.
 */

import type { HostHooks } from "../types";

let _host: HostHooks | null = null;

export function setHostHooks(hooks: HostHooks): void {
  _host = hooks;
}

export function getHostHooks(): HostHooks {
  if (!_host) {
    throw new Error("host hooks not installed");
  }
  return _host;
}
