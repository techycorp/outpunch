import { isUtf8 } from 'node:buffer';
import { IncomingMessage, ServerResponse } from 'node:http';
import { Duplex } from 'node:stream';
import { WebSocketServer, WebSocket } from 'ws';
import {
  OutpunchServer,
  type HeaderPair,
  type OutpunchConnection,
  type TunnelResponse,
} from '../index.js';

// The core's default (ServerConfig::max_body_size).
const DEFAULT_MAX_BODY_SIZE = 10 * 1024 * 1024;
// The core's protocol::MAX_AUTH_MESSAGE_SIZE: the largest message before auth.
const MAX_AUTH_MESSAGE_SIZE = 8 * 1024;

export interface OutpunchAdapterOptions {
  secret: string;
  timeoutMs?: number;
  /** Largest request body in bytes; a larger one is answered 413. Default 10 MB. */
  maxBodySize?: number;
  /** How long a connected client may send nothing (not even a ping) before it is dropped. */
  clientIdleTimeoutMs?: number;
  tunnelPrefix?: string;
  wsPath?: string;
}

export function createOutpunchMiddleware(options: OutpunchAdapterOptions) {
  const server = new OutpunchServer({
    secret: options.secret,
    timeoutMs: options.timeoutMs,
    maxBodySize: options.maxBodySize,
    clientIdleTimeoutMs: options.clientIdleTimeoutMs,
  });
  const maxBodySize = options.maxBodySize ?? DEFAULT_MAX_BODY_SIZE;
  const tunnelPrefix = options.tunnelPrefix ?? '/tunnel';
  const wsPath = options.wsPath ?? '/ws';
  // A frame not written within the request timeout means the client stopped reading: the
  // connection is closed (F7 in spec/FINDINGS.md).
  const writeTimeoutMs = options.timeoutMs ?? 25000;
  const wss = new WebSocketServer({ noServer: true });

  function handleRequest(req: IncomingMessage, res: ServerResponse): boolean {
    const url = new URL(req.url!, `http://${req.headers.host ?? 'localhost'}`);
    if (!url.pathname.startsWith(tunnelPrefix + '/')) return false;

    const remaining = url.pathname.slice(tunnelPrefix.length + 1);
    const slashIndex = remaining.indexOf('/');
    const service = slashIndex === -1 ? remaining : remaining.slice(0, slashIndex);
    const path = slashIndex === -1 ? '' : remaining.slice(slashIndex + 1);

    if (!service) {
      res.writeHead(400);
      endWith(req, res, 'missing service name');
      return true;
    }

    const query: Record<string, string> = {};
    url.searchParams.forEach((v, k) => { query[k] = v; });
    const raw = rawTarget(req.url!, tunnelPrefix, service);

    const headers: Record<string, string> = {};
    // content-length: the tunnel client sets it from the body it forwards.
    const skip = new Set(['host', 'connection', 'upgrade', 'transfer-encoding', 'content-length']);
    for (const [key, value] of Object.entries(req.headers)) {
      if (!skip.has(key) && typeof value === 'string') {
        headers[key] = value;
      }
    }

    // Past maxBodySize the caller gets 413 and the connection closes, which stops the upload;
    // the bytes already read are dropped.
    const chunks: Buffer[] = [];
    let received = 0;
    let tooLarge = false;
    req.on('data', (chunk: Buffer) => {
      if (tooLarge) return;
      received += chunk.length;
      if (received > maxBodySize) {
        tooLarge = true;
        chunks.length = 0;
        res.writeHead(413, { connection: 'close' });
        endWith(req, res, 'request body too large');
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', async () => {
      if (tooLarge) return;
      const response = await server.handleRequest({
        service,
        method: req.method ?? 'GET',
        path,
        query,
        headers,
        headerPairs: headerPairs(req.rawHeaders),
        ...raw,
        ...wireBody(Buffer.concat(chunks)),
      });

      const body = Buffer.from(
        response.body ?? '',
        response.bodyEncoding === 'base64' ? 'base64' : 'utf8',
      );
      // Node throws on a status or header it rejects (from the tunnel client); outside this
      // handler that would be an unhandled rejection, which exits the host.
      try {
        const noBody = req.method === 'HEAD' || response.status === 304;
        const headers = responseHeaders(response, body.length, noBody);
        // On a throwaway response first: a throw leaves the headers before the bad one on the
        // response it is called on, and the 502 would carry them.
        new ServerResponse(req).writeHead(response.status, headers);
        res.writeHead(response.status, headers);
      } catch {
        res.writeHead(502);
        endWith(req, res, 'invalid response from client');
        return;
      }
      endWith(req, res, body);
    });

    return true;
  }

  function handleUpgrade(req: IncomingMessage, socket: Duplex, head: Buffer): boolean {
    const url = new URL(req.url!, `http://${req.headers.host ?? 'localhost'}`);
    if (url.pathname !== wsPath) return false;

    wss.handleUpgrade(req, socket, head, (ws: WebSocket) => {
      const connection = server.createConnection();

      // One message on the socket at a time: ws.send's callback fires once the frame has
      // been written, so the rest wait here, where a request whose caller has already been
      // answered can still be dropped (F5 in spec/FINDINGS.md). The callback's timing is tested
      // by tests/integration/server.test.ts's F7 test.
      const queue: string[] = [];
      let writing = false;
      const flush = () => {
        if (writing || ws.readyState !== WebSocket.OPEN) return;
        let msg = queue.shift();
        while (msg !== undefined && !server.isPending(msg)) msg = queue.shift();
        if (msg === undefined) return;
        writing = true;
        const stalled = setTimeout(() => {
          queue.length = 0;
          connection.close();
          ws.terminate();
        }, writeTimeoutMs);
        ws.send(msg, () => {
          clearTimeout(stalled);
          writing = false;
          flush();
        });
      };

      connection.onMessage((_err: null, msg: string) => {
        queue.push(msg);
        flush();
      });

      // The first message is the auth message; until it arrives the peer is unauthenticated, and
      // one over MAX_AUTH_MESSAGE_SIZE closes the connection without reaching the core. ws offers
      // no supported way to change maxPayload once the socket is set up, so that message has
      // already been read in full (up to ws's maxPayload) by then.
      let beforeAuth = true;
      ws.on('message', (data: Buffer) => {
        if (beforeAuth && data.length > MAX_AUTH_MESSAGE_SIZE) {
          // terminate, not close: after close() ws keeps reading the peer's messages until the
          // close handshake ends or its 30 s close timeout passes.
          connection.close();
          ws.terminate();
          return;
        }
        beforeAuth = false;
        connection.pushMessage(data.toString());
      });

      // A client ping (ws answers it with a pong, R31) counts as a sign of life (R30). Tests in
      // tests/integration/server.test.ts: "server must answer a client's ping with a pong",
      // "client that only pings must stay registered".
      ws.on('ping', () => connection.heartbeat());
      ws.on('pong', () => connection.heartbeat());

      // ws emits 'error' on a protocol violation (e.g. invalid UTF-8) and closes the connection
      // itself; without a listener the error would crash the host.
      ws.on('error', () => {});

      ws.on('close', () => {
        queue.length = 0;
        connection.close();
      });

      connection
        .run()
        .catch(() => {})
        .finally(() => ws.close());
    });

    return true;
  }

  return { handleRequest, handleUpgrade, server };
}

/**
 * The path after `<tunnelPrefix>/<service>/` and the query string, exactly as in the request
 * target (`req.url`, which Node does not decode). No raw path when the target does not start
 * with the prefix and the service as routed (dot segments or encoding the URL parser resolved);
 * the decoded path is used then.
 */
function rawTarget(
  target: string,
  tunnelPrefix: string,
  service: string,
): { rawPath?: string; rawQuery?: string } {
  const queryStart = target.indexOf('?');
  const path = queryStart === -1 ? target : target.slice(0, queryStart);
  const query = queryStart === -1 ? '' : target.slice(queryStart + 1);
  const servicePrefix = `${tunnelPrefix}/${service}`;
  const rest = path.startsWith(servicePrefix) ? path.slice(servicePrefix.length) : undefined;
  if (rest === undefined || (rest !== '' && !rest.startsWith('/'))) return {};
  return { rawPath: rest.slice(1), ...(query === '' ? {} : { rawQuery: query }) };
}

/**
 * Every request header as received: `rawHeaders` keeps repeats, order and name case. Node
 * decodes header bytes as latin1, so `Buffer.from(value, 'latin1')` gives back the bytes sent.
 */
function headerPairs(rawHeaders: readonly string[]): HeaderPair[] {
  return rawHeaders
    .filter((_, i) => i % 2 === 0)
    .map((name, i) => ({ name, value: Buffer.from(rawHeaders[2 * i + 1], 'latin1') }));
}

/**
 * The headers to write: the pairs as a flat `[name, value, ...]` list, which Node writes line by
 * line with repeats and case kept (a latin1 string writes each char as one byte); the map from
 * clients that send no pairs. When the host app has already called `res.setHeader`, Node removes
 * the host's headers of those names and appends each pair, so repeats survive (tested on the Node
 * the tests run on, in "repeated response headers must survive headers the host app set").
 *
 * `Content-Length` is left out, and Node frames the body itself, unless there is one, which is
 * the body's length or, on an answer that has no body (`noBody`: to a HEAD, or a 304), any number.
 */
function responseHeaders(
  response: TunnelResponse,
  bodyLength: number,
  noBody: boolean,
): string[] | Record<string, string> {
  const isLength = ([name]: [string, string]) => name.toLowerCase() === 'content-length';
  const lines = response.headerPairs?.map(
    ({ name, value }): [string, string] => [name, value.toString('latin1')],
  );
  const all = lines ?? Object.entries(response.headers);
  const lengths = all.filter(isLength).map(([, value]) => value);
  const fits =
    lengths.length === 1 &&
    (lengths[0] === String(bodyLength) || (noBody && /^\d+$/.test(lengths[0])));
  const kept = fits ? all : all.filter((line) => !isLength(line));
  return lines === undefined ? Object.fromEntries(kept) : kept.flat();
}

/**
 * Ends `res`, whose head is written, with `body`, or with none where HTTP allows none (to a HEAD, a
 * 1xx, 204 or 304): a host server created with `rejectNonStandardBodyWrites` throws on one there.
 */
function endWith(req: IncomingMessage, res: ServerResponse, body: string | Buffer): void {
  const noBody = req.method === 'HEAD' || res.statusCode < 200 || [204, 304].includes(res.statusCode);
  res.end(noBody ? undefined : body);
}

/** A request body as it goes on the wire: text when UTF-8, otherwise base64. */
function wireBody(buf: Buffer): { body?: string; bodyEncoding?: string } {
  if (buf.length === 0) return {};
  if (isUtf8(buf)) return { body: buf.toString('utf8') };
  return { body: buf.toString('base64'), bodyEncoding: 'base64' };
}
