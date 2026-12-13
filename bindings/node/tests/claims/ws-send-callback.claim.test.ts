// Claim:    ws.send does not call its callback while the socket's write of that frame is pending (HELD), and calls
//           it once when that write completes (FIRES)
// Scope:    ws's WebSocketServer({ noServer: true }) as js/server.ts builds it, upgraded through handleUpgrade on a
//           Duplex the test controls in place of the net.Socket; one small text frame; HELD is checked at each
//           event-loop turn while one of the frame's writes is pending. The Duplex has no _writev, so ws's corked
//           header and payload reach it as two writes where a net.Socket takes one writev; ws passes the callback
//           with the payload's write, the last, so the callback's timing is the same. That a net.Socket's write
//           stays pending while the peer doesn't read is the source claim and the assumption below, not this
//           claim.
// Relied on by: js/server.ts's handleUpgrade, which sends one message at a time and holds the rest until ws.send's
//           callback (a second call would let two writes run at once), and starts the stall timer that closes a
//           connection whose client stopped reading (F5 and F7 in spec/FINDINGS.md)
// Fails if: ws calls the callback when the frame is queued (callback_on_queue: HELD sees it called while the write
//           is pending); never calls it once the write completes (callback_never: FIRES sees no call); or calls it
//           more than once (callback_twice: FIRES sees two calls). Not modelled: a callback on a timer that fires
//           while the write is still pending but after the turn HELD looks at; no ws code path defers it that way
//           (lib/sender.js passes the callback straight to socket.write).
// Control:  FIRES, in the same body: the callback is called once the socket completes the write
import { expect } from 'vitest';
import { assumption, claim, source, standIn, subject } from '@techycorp/nmax';
import {
  completeAll,
  ControlledSocket,
  OPCODE,
  realWs,
  serverFrame,
  turn,
  unreachableWs,
  wsVersion,
  type ServerSide,
  type WsServer,
} from './support/ws.ts';

const NET_DOCS = 'https://nodejs.org/docs/v24.24.0/api/net.html';

// js/server.ts hands ws the net.Socket of an http upgrade; ws passes send's callback to that socket's write.
source('net_socket_write_callback_runs_once_written_out', {
  about: 'node:net',
  statement: "net.Socket's write calls its callback when the data is finally written out, which may not be immediately",
  scope:
    "Node 24.24.0's net docs; outpunch's users run their own Node and CI runs 22 and 24; written out is not said to " +
    'mean accepted by the kernel, which is the assumption below',
  version: '=24.24.0',
  sources: [
    {
      url: NET_DOCS,
      quote: 'The optional callback parameter will be executed when the data is finally written out, which may not be immediately.',
    },
  ],
  timeout: 90_000,
});

const KERNEL_HOLDS_WRITES = assumption('kernel_stops_accepting_writes_from_a_peer_that_does_not_read', {
  about: 'os:tcp',
  statement:
    'once a TCP peer stops reading and the socket buffers fill, the kernel stops accepting writes, so a net.Socket ' +
    'write is not written out until the peer reads again',
  context:
    'untested in TypeScript. The same OS fact is the Ruby claim C31 (adapters/ruby/rack: write_nonblock returns ' +
    ':wait_writable once the peer stops reading), on loopback. Seen 2026-12-13 on macOS arm64 loopback, Node 26.13.0, ' +
    'ws 8.20.0, by the retired ws vendor test: under half of 50 256 KiB frames had their callback while the client ' +
    'was paused, all 50 once it resumed',
});

const WS = subject<WsServer>({ about: 'npm:ws', real: realWs, unreachable: unreachableWs, versionProbe: wsVersion });

/** A server side that writes the frame and hands it to `onWritten` instead of waiting for the write. */
const writingSide =
  (onWritten: (cb: (err?: Error | null) => void) => void) =>
  (socket: ControlledSocket): ServerSide => ({
    send: (data, cb) => {
      socket.write(serverFrame(OPCODE.text, Buffer.from(data)));
      onWritten(cb);
    },
    on: () => undefined,
  });

const callbackOnQueue = standIn(WS, 'callback_on_queue', () => ({ upgrade: writingSide((cb) => process.nextTick(cb)) }));

const callbackNever = standIn(WS, 'callback_never', () => ({ upgrade: writingSide(() => undefined) }));

/** A server side that waits for the write, then calls the callback twice. */
const callbackTwice = standIn(WS, 'callback_twice', () => ({
  upgrade: (socket) => ({
    send: (data, cb) => {
      socket.write(serverFrame(OPCODE.text, Buffer.from(data)), () => {
        cb();
        cb();
      });
    },
    on: () => undefined,
  }),
}));

type Observed = { readonly calledWhilePending: boolean; readonly calls: number };

const MAX_WRITES = 8;

/** Sends one frame and completes the socket's writes one turn apart, noting whether the callback came early. */
async function sendAndComplete(server: WsServer): Promise<Observed> {
  const socket = new ControlledSocket(false);
  try {
    const side = server.upgrade(socket);
    await completeAll(socket);
    let calls = 0;
    side.send('x', () => {
      calls++;
    });
    await turn();
    if (socket.pendingWrites === 0) throw new Error('ws.send handed the socket no write');
    let calledWhilePending = false;
    for (let i = 0; socket.pendingWrites > 0; i++) {
      if (i === MAX_WRITES) throw new Error(`the frame took more than ${MAX_WRITES} writes`);
      calledWhilePending ||= calls > 0;
      socket.completeNext();
      await turn();
    }
    return { calledWhilePending, calls };
  } finally {
    socket.destroy();
  }
}

claim(
  WS,
  'ws_send_calls_its_callback_only_after_the_socket_write_completes',
  {
    clauses: {
      HELD: "ws.send does not call its callback while the socket's write of that frame is pending",
      FIRES: 'and calls it once when that write completes',
    },
    scope:
      "ws's WebSocketServer({ noServer: true }) as js/server.ts builds it, upgraded through handleUpgrade on a Duplex " +
      'the test controls in place of the net.Socket; one small text frame; HELD is checked at each event-loop turn ' +
      "while one of the frame's writes is pending; the Duplex has no _writev, so ws's corked header and payload " +
      'reach it as two writes where a net.Socket takes one writev, with the callback on the last, so its timing is ' +
      'the same',
    version: '>=8.20.0, <9',
    dependsOn: [KERNEL_HOLDS_WRITES],
    control: 'none',
    failsIf: { HELD: [callbackOnQueue], FIRES: [callbackNever, callbackTwice] },
  },
  async (server, t) => {
    const seen = await sendAndComplete(server);
    t.clause('HELD', () => expect(seen.calledWhilePending).toBe(false));
    t.clause('FIRES', () => expect(seen.calls).toBe(1));
  },
);
