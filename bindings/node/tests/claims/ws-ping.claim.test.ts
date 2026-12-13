// Claim:    a ws server emits 'ping' with the payload of a client's ping (EMITS), and writes a pong frame with the
//           same payload (ECHOES)
// Scope:    ws's WebSocketServer({ noServer: true }) as js/server.ts builds it (default autoPong), upgraded through
//           handleUpgrade on a Duplex the test controls in place of the net.Socket; one masked ping with a one-byte
//           payload
// Relied on by: js/server.ts's handleUpgrade, which counts a client ping as a sign of life through ws's 'ping'
//           event (R30), and leaves the pong to ws, which the client's idle check needs (R31)
// Fails if: ws answers pings without emitting 'ping' (no_ping_event: EMITS sees no event; the adapter could not
//           count pings), or answers with a pong of another payload (other_payload_pong: ECHOES finds only a pong
//           carrying "q"). Not modelled: no pong at all, which ECHOES fails the same way (no pong with "p" written).
// Control:  none: both clauses are positive
import { expect } from 'vitest';
import { claim, standIn, subject } from '@techycorp/nmax';
import {
  clientFrame,
  ControlledSocket,
  decodeFrames,
  OPCODE,
  realWs,
  serverFrame,
  turn,
  unreachableWs,
  wsVersion,
  type Frame,
  type ServerSide,
  type WsServer,
} from './support/ws.ts';

const PAYLOAD = 'p';

const WS = subject<WsServer>({ about: 'npm:ws', real: realWs, unreachable: unreachableWs, versionProbe: wsVersion });

/** A server side that answers each client ping with a pong of `pongPayload`, and emits 'ping' if `emits`. */
const pingingSide =
  (emits: boolean, pongPayload: (ping: string) => string) =>
  (socket: ControlledSocket): ServerSide => {
    const listeners: Array<(data: Buffer) => void> = [];
    socket.on('data', (chunk: Buffer) =>
      decodeFrames(chunk, true)
        .filter((frame) => frame.opcode === OPCODE.ping)
        .forEach((frame) => {
          socket.write(serverFrame(OPCODE.pong, Buffer.from(pongPayload(frame.payload))));
          if (emits) listeners.forEach((listener) => listener(Buffer.from(frame.payload)));
        }),
    );
    return {
      send: () => undefined,
      on: (_event, listener) => listeners.push(listener),
    };
  };

const noPingEvent = standIn(WS, 'no_ping_event', () => ({ upgrade: pingingSide(false, (ping) => ping) }));

const otherPayloadPong = standIn(WS, 'other_payload_pong', () => ({ upgrade: pingingSide(true, () => 'q') }));

type Observed = { readonly pings: readonly string[]; readonly frames: readonly Frame[] };

const MAX_TURNS = 16;

/** Sends one client ping and reads what the server side emitted and wrote back. */
async function pingOnce(server: WsServer): Promise<Observed> {
  const socket = new ControlledSocket(true);
  try {
    const side = server.upgrade(socket);
    const pings: string[] = [];
    side.on('ping', (data) => pings.push(data.toString()));
    const handshake = socket.written.length;
    socket.push(clientFrame(OPCODE.ping, Buffer.from(PAYLOAD)));
    const frames = () => decodeFrames(socket.written.subarray(handshake), false);
    // A hang guard, not a timing window: with no I/O, ws answers within a turn or two.
    for (let i = 0; i < MAX_TURNS && (pings.length === 0 || frames().length === 0); i++) await turn();
    return { pings, frames: frames() };
  } finally {
    socket.destroy();
  }
}

claim(
  WS,
  'ws_server_emits_ping_and_writes_a_same_payload_pong',
  {
    clauses: {
      EMITS: "a ws server emits 'ping' with the payload of a client's ping",
      ECHOES: 'and writes a pong frame with the same payload',
    },
    scope:
      "ws's WebSocketServer({ noServer: true }) as js/server.ts builds it (default autoPong), upgraded through " +
      'handleUpgrade on a Duplex the test controls in place of the net.Socket; one masked ping with a one-byte payload',
    version: '>=8.20.0, <9',
    control: 'none',
    failsIf: { EMITS: [noPingEvent], ECHOES: [otherPayloadPong] },
  },
  async (server, t) => {
    const seen = await pingOnce(server);
    t.clause('EMITS', () => expect(seen.pings).toContain(PAYLOAD));
    t.clause('ECHOES', () => expect(seen.frames).toContainEqual({ opcode: OPCODE.pong, payload: PAYLOAD }));
  },
);
