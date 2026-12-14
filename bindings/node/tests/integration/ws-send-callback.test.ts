// js/server.ts's flush() keeps one message on the socket at a time and runs a stall timer per frame
// (F5 and F7 in spec/FINDINGS.md); both rest on ws.send calling its callback only once the socket's
// write of the frame completes, and only once. These tests drive the real ws, built as js/server.ts
// builds it, on a socket whose writes complete only when the test says so.
import type { IncomingMessage } from 'node:http';
import { Duplex } from 'node:stream';
import { describe, expect, test } from 'vitest';
import { WebSocketServer, type WebSocket } from 'ws';

/**
 * A socket the test controls, in place of the net.Socket an http upgrade hands js/server.ts: each
 * write stays pending until `completeNext()`. It has no `_writev`, so ws's corked header and payload
 * arrive as two writes where a net.Socket takes one writev; ws passes send's callback with the last.
 */
class ControlledSocket extends Duplex {
  readonly #pending: Array<(err?: Error | null) => void> = [];

  override _read(): void {}

  override _write(_chunk: Buffer, _encoding: BufferEncoding, callback: (err?: Error | null) => void): void {
    this.#pending.push(callback);
  }

  get pendingWrites(): number {
    return this.#pending.length;
  }

  completeNext(): void {
    const callback = this.#pending.shift();
    if (callback === undefined) throw new Error('completeNext: no write is pending');
    callback();
  }

  // net.Socket methods ws calls on the socket it takes over.
  setTimeout(): this {
    return this;
  }

  setNoDelay(): this {
    return this;
  }

  setKeepAlive(): this {
    return this;
  }
}

/** One turn of the event loop: every pending process.nextTick and promise callback has run. */
const turn = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));

const MAX_WRITES = 16;

/** Completes the socket's pending writes one turn apart, calling `beforeEach` before each one. */
async function completeAll(socket: ControlledSocket, beforeEach: () => void = () => {}): Promise<void> {
  for (let i = 0; socket.pendingWrites > 0; i++) {
    if (i === MAX_WRITES) throw new Error(`still ${socket.pendingWrites} writes pending after ${MAX_WRITES}`);
    beforeEach();
    socket.completeNext();
    await turn();
  }
}

/** An upgrade request as Node's http server would hand it to js/server.ts's handleUpgrade. */
const upgradeRequest = (): IncomingMessage =>
  ({
    method: 'GET',
    url: '/ws',
    headers: {
      host: 'localhost',
      connection: 'Upgrade',
      upgrade: 'websocket',
      'sec-websocket-key': 'dGhlIHNhbXBsZSBub25jZQ==',
      'sec-websocket-version': '13',
    },
  }) as unknown as IncomingMessage;

type Upgraded = { readonly ws: WebSocket; readonly socket: ControlledSocket };

/** A controlled socket upgraded through ws's WebSocketServer({ noServer: true }), handshake written out. */
const wsTest = test.extend<{ upgraded: Upgraded }>({
  upgraded: async ({}, use) => {
    const wss = new WebSocketServer({ noServer: true });
    const socket = new ControlledSocket();
    let ws: WebSocket | undefined;
    wss.handleUpgrade(upgradeRequest(), socket, Buffer.alloc(0), (upgradedWs) => {
      upgradedWs.on('error', () => {});
      ws = upgradedWs;
    });
    // With no verifyClient, ws completes the upgrade before handleUpgrade returns.
    if (ws === undefined) throw new Error('ws refused the upgrade');
    await completeAll(socket);
    await use({ ws, socket });
    socket.destroy();
    wss.close();
  },
});

type Observed = { readonly calledWhilePending: boolean; readonly calls: number };

/** Sends one small text frame and completes its writes one turn apart, noting when the callback ran. */
async function sendAndComplete({ ws, socket }: Upgraded): Promise<Observed> {
  let calls = 0;
  ws.send('x', () => {
    calls++;
  });
  await turn();
  if (socket.pendingWrites === 0) throw new Error('ws.send handed the socket no write');
  let calledWhilePending = false;
  await completeAll(socket, () => {
    calledWhilePending ||= calls > 0;
  });
  return { calledWhilePending, calls };
}

describe('ws.send', () => {
  wsTest("must not call its callback while the socket's write of the frame is pending", async ({ upgraded }) => {
    expect((await sendAndComplete(upgraded)).calledWhilePending).toBe(false);
  });

  wsTest("must call its callback exactly once when the socket's write of the frame completes", async ({ upgraded }) => {
    expect((await sendAndComplete(upgraded)).calls).toBe(1);
  });
});
