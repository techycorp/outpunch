// Shared by the ws claims (tests/claims/*.claim.test.ts): a socket the test controls, a minimal
// WebSocket frame codec, and the real subject, ws's WebSocketServer built as js/server.ts builds it.
import type { IncomingMessage } from 'node:http';
import { Duplex } from 'node:stream';
import { WebSocketServer } from 'ws';
import wsPackage from 'ws/package.json' with { type: 'json' };

/** The part of ws's server-side WebSocket that js/server.ts uses and the claims drive. */
export type ServerSide = {
  readonly send: (data: string, cb: (err?: Error | null) => void) => void;
  readonly on: (event: 'ping', listener: (data: Buffer) => void) => unknown;
};

/** The subject's value: upgrades a socket to a server-side WebSocket. */
export type WsServer = { readonly upgrade: (socket: ControlledSocket) => ServerSide };

export const OPCODE = { text: 0x1, ping: 0x9, pong: 0xa } as const;

/**
 * A socket the test controls, in place of the net.Socket an http upgrade hands js/server.ts.
 * Each write handed to it stays pending until `completeNext()` (unless `autoComplete`), and the
 * test pushes the bytes the peer sends. It has no `_writev`: a corked frame (ws corks header and payload)
 * arrives as two writes, one at a time, where a net.Socket takes one writev; the callback rides the last write
 * either way.
 */
export class ControlledSocket extends Duplex {
  readonly #pending: Array<(err?: Error | null) => void> = [];
  readonly #written: Buffer[] = [];

  constructor(private readonly autoComplete: boolean) {
    super();
  }

  override _read(): void {}

  override _write(chunk: Buffer, _encoding: BufferEncoding, callback: (err?: Error | null) => void): void {
    this.#written.push(Buffer.from(chunk));
    if (this.autoComplete) callback();
    else this.#pending.push(callback);
  }

  /** The writes handed to the socket and not yet completed. */
  get pendingWrites(): number {
    return this.#pending.length;
  }

  /** Every byte handed to the socket so far, completed or not. */
  get written(): Buffer {
    return Buffer.concat(this.#written);
  }

  /** Completes the oldest pending write. */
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
export const turn = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));

/** Completes the socket's pending writes, at most `limit`, one turn apart. */
export async function completeAll(socket: ControlledSocket, limit = 16): Promise<void> {
  for (let i = 0; socket.pendingWrites > 0; i++) {
    if (i === limit) throw new Error(`completeAll: still ${socket.pendingWrites} writes pending after ${limit}`);
    socket.completeNext();
    await turn();
  }
}

const SHORT = 126;
const MASK = Buffer.from([0x12, 0x34, 0x56, 0x78]);

const xorMask = (bytes: Buffer, mask: Buffer): Buffer => Buffer.from(bytes.map((byte, i) => byte ^ mask[i % 4]!));

/** A client-to-server frame: FIN set, masked as RFC 6455 requires of a client, payload under 126 bytes. */
export function clientFrame(opcode: number, payload: Buffer): Buffer {
  if (payload.length >= SHORT) throw new Error('clientFrame: payloads of 126 bytes or more are not supported');
  return Buffer.concat([Buffer.from([0x80 | opcode, 0x80 | payload.length]), MASK, xorMask(payload, MASK)]);
}

/** A server-to-client frame: FIN set, unmasked, payload under 126 bytes. */
export function serverFrame(opcode: number, payload: Buffer): Buffer {
  if (payload.length >= SHORT) throw new Error('serverFrame: payloads of 126 bytes or more are not supported');
  return Buffer.concat([Buffer.from([0x80 | opcode, payload.length]), payload]);
}

export type Frame = { readonly opcode: number; readonly payload: string };

/**
 * Decodes back-to-back frames with payloads under 126 bytes; `masked` for client-to-server frames.
 * Throws on anything else, so a stray byte can't pass as a frame.
 */
export function decodeFrames(bytes: Buffer, masked: boolean): readonly Frame[] {
  if (bytes.length === 0) return [];
  const second = bytes[1];
  if (second === undefined) throw new Error('decodeFrames: a frame header is cut short');
  if ((second & 0x80) !== (masked ? 0x80 : 0)) throw new Error('decodeFrames: a frame has the wrong mask bit');
  const length = second & 0x7f;
  if (length >= SHORT) throw new Error('decodeFrames: a frame has an extended length');
  const start = 2 + (masked ? 4 : 0);
  const end = start + length;
  if (end > bytes.length) throw new Error('decodeFrames: a frame is cut short');
  const body = bytes.subarray(start, end);
  const payload = masked ? xorMask(body, bytes.subarray(2, start)) : body;
  return [{ opcode: bytes[0]! & 0x0f, payload: payload.toString() }, ...decodeFrames(bytes.subarray(end), masked)];
}

/** An upgrade request as Node's http server would hand it to js/server.ts's handleUpgrade. */
function upgradeRequest(): IncomingMessage {
  return {
    method: 'GET',
    url: '/ws',
    headers: {
      host: 'localhost',
      connection: 'Upgrade',
      upgrade: 'websocket',
      'sec-websocket-key': 'dGhlIHNhbXBsZSBub25jZQ==',
      'sec-websocket-version': '13',
    },
  } as unknown as IncomingMessage;
}

/** The real subject: ws's WebSocketServer with js/server.ts's options, upgrading through handleUpgrade. */
export function realWs(): WsServer & Disposable {
  const wss = new WebSocketServer({ noServer: true });
  return {
    upgrade: (socket) => {
      let upgraded: ServerSide | undefined;
      wss.handleUpgrade(upgradeRequest(), socket, Buffer.alloc(0), (ws) => {
        ws.on('error', () => {});
        upgraded = ws;
      });
      // With no verifyClient, ws completes the upgrade before handleUpgrade returns.
      if (upgraded === undefined) throw new Error(`ws refused the upgrade: ${socket.written.toString()}`);
      return upgraded;
    },
    [Symbol.dispose]: () => wss.close(),
  };
}

/** A subject value for an unreachable ws: every upgrade fails. */
export const unreachableWs = (): WsServer => ({
  upgrade: () => {
    throw new Error('ws unreachable: no WebSocketServer to upgrade with');
  },
});

/** The installed ws's version, from its package.json. */
export const wsVersion = (): string => wsPackage.version;
