/**
 * Coordination channel — metadata-only message plane between the UI and the
 * engine behind the installed `Transport`. Incoming messages are dispatched by
 * their tagged `type`.
 */

import type { ChannelMessage, MutationRequest, ReadRequest } from "../types";
import { getTransport } from "./transport";

type MessageType = ChannelMessage["type"];

type Handler<T extends MessageType> = (msg: Extract<ChannelMessage, { type: T }>) => void;

type AnyHandler = (msg: ChannelMessage) => void;

const handlers = new Map<MessageType, Set<AnyHandler>>();
let dispatcherInstalled = false;

function dispatch(msg: ChannelMessage) {
  const set = handlers.get(msg.type);
  if (!set) return;
  for (const fn of set) {
    try {
      fn(msg);
    } catch (err) {
      // eslint-disable-next-line no-console
      console.error(`[channel] handler for ${msg.type} threw`, err);
    }
  }
}

/**
 * Subscribe to one variant of `ChannelMessage`. Returns an unsubscribe fn.
 */
export function onChannelMessage<T extends MessageType>(
  type: T,
  handler: Handler<T>,
): () => void {
  let set = handlers.get(type);
  if (!set) {
    set = new Set();
    handlers.set(type, set);
  }
  const wrapped = handler as unknown as AnyHandler;
  set.add(wrapped);
  return () => {
    set!.delete(wrapped);
  };
}

// ── Mutation protocol ────────────────────────────────────────────────────────
// Editor-state mutations sent to the engine. Results land via channel
// notifications (`layer_stack_snapshot`, `snapshot_saved`, ...) — no return
// value, fire-and-forget on the caller's side.

/**
 * Send an editor-state mutation. Fire-and-forget: the returned Promise
 * resolves once the transport has acknowledged the dispatch, but state
 * updates land via the `LayerStackSnapshot` channel message.
 */
export async function sendMutation(request: MutationRequest): Promise<void> {
  await getTransport().sendMutation(request);
}

// ── Read protocol ────────────────────────────────────────────────────────────
// Reads (list_*/get_*) ride the same channel as mutations: the request is sent
// with a `read_id` and the engine pushes the typed result back as a
// `read_response` channel message keyed by that id.

let nextReadId = 1;

/**
 * Send a read request and resolve with the typed payload value. Caller
 * supplies the expected `kind` discriminant — if the engine returns a different
 * kind the Promise rejects.
 */
export async function sendRead<T>(
  request: ReadRequest,
  expectedKind: string,
): Promise<T> {
  const transport = getTransport();
  const readId = nextReadId++;
  return new Promise<T>((resolve, reject) => {
    let settled = false;
    const unsubResponse = onChannelMessage("read_response", (msg) => {
      if (msg.read_id !== readId || settled) return;
      if (!msg.done) return; // ignore intermediate chunks
      settled = true;
      unsubResponse();
      unsubFailed();
      if (msg.kind !== expectedKind) {
        reject(
          new Error(
            `read_response kind mismatch: expected ${expectedKind}, got ${msg.kind}`,
          ),
        );
        return;
      }
      resolve(msg.value as T);
    });
    const unsubFailed = onChannelMessage("read_failed", (msg) => {
      if (msg.read_id !== readId || settled) return;
      settled = true;
      unsubResponse();
      unsubFailed();
      reject(new Error(msg.message));
    });
    transport.sendRead(readId, request).catch((err) => {
      if (settled) return;
      settled = true;
      unsubResponse();
      unsubFailed();
      reject(err);
    });
  });
}

/**
 * Install the transport's coordination-channel handler. Idempotent — only
 * the first call registers; subsequent calls are no-ops.
 */
export function installCoordinationChannelFromTransport(): void {
  if (dispatcherInstalled) return;
  dispatcherInstalled = true;
  getTransport().onMessage(dispatch);
}
