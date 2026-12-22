import { test, expect, afterEach } from 'vitest';
import {
  createServer,
  request as httpRequest,
  type IncomingMessage,
  type Server,
  type ServerOptions,
  type ServerResponse,
} from 'node:http';
import { connect, type Socket } from 'node:net';
import { WebSocket } from 'ws';
import { createOutpunchMiddleware } from '../../js/server.js';

let httpServer: Server | null = null;

afterEach(() => {
  httpServer?.close();
  httpServer = null;
});

/** `hostMiddleware` runs on each request before the adapter, as a host app's middleware would. */
function startServer(
  options: Parameters<typeof createOutpunchMiddleware>[0],
  hostMiddleware: (res: ServerResponse) => void = () => {},
  serverOptions: ServerOptions = {},
): Promise<number> {
  return new Promise((resolve) => {
    const { handleRequest, handleUpgrade } = createOutpunchMiddleware(options);

    httpServer = createServer(serverOptions, (req, res) => {
      hostMiddleware(res);
      if (!handleRequest(req, res)) {
        res.writeHead(404);
        res.end('not found');
      }
    });

    httpServer.on('upgrade', (req, socket, head) => {
      if (!handleUpgrade(req, socket, head)) {
        socket.destroy();
      }
    });

    httpServer.listen(0, '127.0.0.1', () => {
      const addr = httpServer!.address();
      resolve(typeof addr === 'object' ? addr!.port : 0);
    });
  });
}

function connectClient(port: number, path = '/ws'): Promise<WebSocket> {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`ws://127.0.0.1:${port}${path}`);
    ws.on('open', () => resolve(ws));
    ws.on('error', reject);
  });
}

function waitForMessage(ws: WebSocket): Promise<string> {
  return new Promise((resolve) => {
    ws.once('message', (data) => resolve(data.toString()));
  });
}

async function connectAndAuth(port: number, secret: string, service: string): Promise<WebSocket> {
  const ws = await connectClient(port);
  ws.send(JSON.stringify({ type: 'auth', token: secret, service }));
  const resp = await waitForMessage(ws);
  expect(JSON.parse(resp).type).toBe('auth_ok');
  return ws;
}

function echoClient(ws: WebSocket) {
  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: { 'content-type': 'text/plain' },
        body: `echo: ${msg.method} /${msg.path}`,
      }));
    }
  });
}

// --- HTTP tunnel handler: routing ---

test('full GET round-trip through tunnel', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');
  echoClient(ws);

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/api/hello`);
  expect(resp.status).toBe(200);
  expect(await resp.text()).toBe('echo: GET /api/hello');
  ws.close();
});

test('returns 502 when no client connected', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 1000 });
  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/no-service/test`);
  expect(resp.status).toBe(502);
});

test('passes through non-tunnel requests', async () => {
  const port = await startServer({ secret: 's' });
  const resp = await fetch(`http://127.0.0.1:${port}/not-a-tunnel`);
  expect(resp.status).toBe(404);
  expect(await resp.text()).toBe('not found');
});

test('returns 400 for missing service name', async () => {
  const port = await startServer({ secret: 's' });
  // /tunnel/ with trailing slash but no service name
  const resp = await fetch(`http://127.0.0.1:${port}/tunnel//some-path`);
  expect(resp.status).toBe(400);
  expect(await resp.text()).toBe('missing service name');
});

test('handles service name with no subpath', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');
  echoClient(ws);

  // /tunnel/svc without trailing slash — still routed (path is "svc")
  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc`, { redirect: 'manual' });
  // Depends on whether the fetch redirect adds a slash
  // The URL /tunnel/svc starts with /tunnel/ so it matches
  expect(resp.status).toBe(200);
  ws.close();
});

test('handles service with empty subpath', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: {},
        body: `path: [${msg.path}]`,
      }));
    }
  });

  // /tunnel/svc/ — service is "svc", path is ""
  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/`);
  expect(resp.status).toBe(200);
  expect(await resp.text()).toBe('path: []');
  ws.close();
});

// --- HTTP methods ---

test('forwards POST with body', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: {},
        body: `got: ${msg.body}`,
      }));
    }
  });

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/echo`, {
    method: 'POST',
    body: 'hello world',
  });
  expect(resp.status).toBe(200);
  expect(await resp.text()).toBe('got: hello world');
  ws.close();
});

async function tunneledRequest(body: Uint8Array<ArrayBuffer>): Promise<Record<string, unknown>> {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');
  const received = new Promise<Record<string, unknown>>((resolve) => {
    ws.on('message', (data) => {
      const msg = JSON.parse(data.toString());
      if (msg.type === 'request') {
        ws.send(JSON.stringify({ type: 'response', request_id: msg.request_id, status: 200 }));
        resolve(msg);
      }
    });
  });
  await fetch(`http://127.0.0.1:${port}/tunnel/svc/upload`, { method: 'POST', body });
  ws.close();
  return received;
}

test('non-UTF-8 request body must be sent as base64', async () => {
  const msg = await tunneledRequest(new Uint8Array([0xff, 0xfe, 0x00]));
  expect(msg.body).toBe('//4A');
  expect(msg.body_encoding).toBe('base64');
  expect(msg.headers).not.toHaveProperty('content-length');
});

test('UTF-8 request body must be sent as text with no body_encoding', async () => {
  const msg = await tunneledRequest(new TextEncoder().encode('héllo'));
  expect(msg.body).toBe('héllo');
  expect(msg).not.toHaveProperty('body_encoding');
});

test('forwards PUT request', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');
  echoClient(ws);

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/resource`, { method: 'PUT' });
  expect(resp.status).toBe(200);
  expect(await resp.text()).toBe('echo: PUT /resource');
  ws.close();
});

test('forwards DELETE request', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');
  echoClient(ws);

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/item/42`, { method: 'DELETE' });
  expect(resp.status).toBe(200);
  expect(await resp.text()).toBe('echo: DELETE /item/42');
  ws.close();
});

test('forwards PATCH request', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');
  echoClient(ws);

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/update`, { method: 'PATCH' });
  expect(resp.status).toBe(200);
  expect(await resp.text()).toBe('echo: PATCH /update');
  ws.close();
});

// --- Query parameters ---

test('forwards query parameters', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: {},
        body: JSON.stringify(msg.query),
      }));
    }
  });

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/search?foo=bar&n=42`);
  expect(resp.status).toBe(200);
  const body = JSON.parse(await resp.text());
  expect(body.foo).toBe('bar');
  expect(body.n).toBe('42');
  ws.close();
});

/** The request message the client gets for `GET <target>`, sent with node:http so the target
 * goes out exactly as written. */
async function tunneledTarget(target: string): Promise<Record<string, unknown>> {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');
  const received = waitForMessage(ws);
  const req = httpRequest({ port, host: '127.0.0.1', method: 'GET', path: target });
  req.on('error', () => {});
  req.end();
  const msg = JSON.parse(await received);
  req.destroy();
  ws.close();
  return msg;
}

test('the raw path and query must be sent as the caller wrote them', async () => {
  const msg = await tunneledTarget('/tunnel/svc/files/a%2Fb?q=a%26b&x=1&x=2&flag&e=%3D%23%25');
  expect([msg.raw_path, msg.raw_query]).toStrictEqual(
    ['files/a%2Fb', 'q=a%26b&x=1&x=2&flag&e=%3D%23%25'],
  );
});

test('an encoded ..%2F must stay encoded in the raw path', async () => {
  const msg = await tunneledTarget('/tunnel/svc/..%2F..%2Fsecret');
  expect(msg.raw_path).toBe('..%2F..%2Fsecret');
});

test('a request without a path must have an empty raw path', async () => {
  const msg = await tunneledTarget('/tunnel/svc?a=1');
  expect([msg.raw_path, msg.raw_query]).toStrictEqual(['', 'a=1']);
});

test('an empty query must be sent as no raw query', async () => {
  const msg = await tunneledTarget('/tunnel/svc/x?');
  expect([msg.raw_path, 'raw_query' in msg]).toStrictEqual(['x', false]);
});

test('a target whose dot segments change the service must send no raw path', async () => {
  const msg = await tunneledTarget('/tunnel/other/../svc/x?a=1');
  expect([msg.path, 'raw_path' in msg, 'raw_query' in msg]).toStrictEqual(['x', false, false]);
});

test('the decoded query must still be sent for old clients', async () => {
  const msg = await tunneledTarget('/tunnel/svc/x?q=a%26b');
  expect([msg.path, msg.query]).toStrictEqual(['x', { q: 'a&b' }]);
});

test('handles request with no query parameters', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: {},
        body: JSON.stringify(msg.query),
      }));
    }
  });

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/no-query`);
  expect(resp.status).toBe(200);
  const body = JSON.parse(await resp.text());
  expect(Object.keys(body).length).toBe(0);
  ws.close();
});

// --- Headers ---

test('forwards request headers (skips hop-by-hop)', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: {},
        body: JSON.stringify(msg.headers),
      }));
    }
  });

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/headers`, {
    headers: { 'x-custom': 'my-value', 'accept': 'application/json' },
  });
  expect(resp.status).toBe(200);
  const body = JSON.parse(await resp.text());
  expect(body['x-custom']).toBe('my-value');
  expect(body['accept']).toBe('application/json');
  // host should be filtered
  expect(body['host']).toBeUndefined();
  ws.close();
});

test('response headers are forwarded back to client', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: { 'x-custom-resp': 'resp-value', 'content-type': 'application/json' },
        body: '{}',
      }));
    }
  });

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/with-headers`);
  expect(resp.status).toBe(200);
  expect(resp.headers.get('x-custom-resp')).toBe('resp-value');
  expect(resp.headers.get('content-type')).toBe('application/json');
  ws.close();
});

/** Writes `request` (raw bytes, with `Connection: close`) to the server over TCP and returns
 * everything it answers until it closes the connection. */
function rawExchange(port: number, request: Buffer): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    const socket = connect(port, '127.0.0.1', () => socket.write(request));
    const chunks: Buffer[] = [];
    socket.on('data', (chunk: Buffer) => chunks.push(chunk));
    socket.on('end', () => resolve(Buffer.concat(chunks)));
    socket.on('error', reject);
  });
}

/** The header lines of a raw HTTP response head, as latin1 text (one char per byte). */
function headerLines(raw: Buffer): string[] {
  const head = raw.toString('latin1').split('\r\n\r\n')[0];
  return head.split('\r\n').slice(1);
}

test('request headers must be sent as pairs with repeats, order, case and raw bytes', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');
  const received = waitForMessage(ws);
  const request = Buffer.concat([
    Buffer.from(
      'POST /tunnel/svc/x HTTP/1.1\r\nHost: localhost\r\nCookie: a=1\r\nX-Multi: one\r\n' +
        'cookie: b=2\r\nX-Multi: two\r\nX-Bytes: Jos',
    ),
    Buffer.from([0xe9]),
    Buffer.from('\r\nConnection: close\r\nContent-Length: 0\r\n\r\n'),
  ]);
  const exchange = rawExchange(port, request).catch(() => Buffer.alloc(0));

  const msg = JSON.parse(await received);

  expect(msg.header_pairs).toStrictEqual([
    ['Cookie', 'a=1'],
    ['X-Multi', 'one'],
    ['cookie', 'b=2'],
    ['X-Multi', 'two'],
    ['X-Bytes', Buffer.from('Jos\u00e9', 'latin1').toString('base64'), 'base64'],
    ['Content-Length', '0'],
  ]);
  ws.close();
  await exchange;
});

test('response header pairs must be written with repeats, case and raw bytes', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');
  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: { 'set-cookie': 'from-the-map' },
        header_pairs: [
          ['Set-Cookie', 'a=1'],
          ['X-Bytes', Buffer.from('Jos\u00e9', 'latin1').toString('base64'), 'base64'],
          ['set-cookie', 'b=2'],
        ],
        body: 'ok',
      }));
    }
  });

  const raw = await rawExchange(
    port,
    Buffer.from('GET /tunnel/svc/x HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n'),
  );

  const lines = headerLines(raw);
  expect(lines.filter((l) => /^(set-cookie|x-bytes):/i.test(l))).toStrictEqual([
    'Set-Cookie: a=1',
    'X-Bytes: Jos\u00e9',
    'set-cookie: b=2',
  ]);
  ws.close();
});

/** Starts the server with `hostMiddleware`, answers every request with `response`'s fields,
 * and returns the raw HTTP response the caller gets to a `method` request. */
async function rawResponseFor(
  response: Record<string, unknown>,
  hostMiddleware?: (res: ServerResponse) => void,
  method = 'GET',
): Promise<Buffer> {
  const port = await startServer({ secret: 's', timeoutMs: 5000 }, hostMiddleware);
  const ws = await connectAndAuth(port, 's', 'svc');
  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({ type: 'response', request_id: msg.request_id, status: 200, body: 'ok', ...response }));
    }
  });
  const raw = await rawExchange(
    port,
    Buffer.from(`${method} /tunnel/svc/x HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n`),
  );
  ws.close();
  return raw;
}

/** The header lines of `rawResponseFor`'s response, a 200. */
async function responseLinesFor(
  response: Record<string, unknown>,
  hostMiddleware?: (res: ServerResponse) => void,
): Promise<string[]> {
  const raw = await rawResponseFor(response, hostMiddleware);
  expect(raw.toString('latin1')).toMatch(/^HTTP\/1\.1 200 /);
  return headerLines(raw);
}

/** A raw response's status, its lines that frame the body, and everything after the head. */
function framing(raw: Buffer): { status: string; lines: string[]; rest: string } {
  const text = raw.toString('latin1');
  return {
    status: text.split(' ')[1],
    lines: headerLines(raw).filter((l) => /^(content-length|transfer-encoding):/i.test(l)),
    rest: text.slice(text.indexOf('\r\n\r\n') + 4),
  };
}

test('an empty response pair list must write no header from the map', async () => {
  const lines = await responseLinesFor({
    headers: { 'x-map': 'from-the-map', 'keep-alive': 'timeout=99' },
    header_pairs: [],
  });
  expect(lines.filter((l) => /^(x-map|keep-alive):/i.test(l))).toStrictEqual([]);
});

test('repeated response headers must survive headers the host app set before writeHead', async () => {
  const lines = await responseLinesFor(
    { headers: {}, header_pairs: [['Set-Cookie', 'a=1'], ['Set-Cookie', 'b=2']] },
    (res) => res.setHeader('X-Powered-By', 'Express'),
  );
  expect(lines.filter((l) => /^(set-cookie|x-powered-by):/i.test(l)).sort()).toStrictEqual([
    'Set-Cookie: a=1',
    'Set-Cookie: b=2',
    'X-Powered-By: Express',
  ]);
});

// --- Response framing ---

// Node frames a body whose length it is not told as chunks.
const CHUNKED_OK = { status: '200', lines: ['Transfer-Encoding: chunked'], rest: '2\r\nok\r\n0\r\n\r\n' };

test.each([
  { name: 'longer than the body', response: { headers: {}, header_pairs: [['Content-Length', '99']] } },
  { name: 'shorter than the body', response: { headers: {}, header_pairs: [['content-length', '1']] } },
  { name: 'longer than the body, in the map', response: { headers: { 'Content-Length': '99' } } },
  {
    name: 'sent twice with different values',
    response: { headers: {}, header_pairs: [['Content-Length', '2'], ['content-length', '99']] },
  },
])('a Content-Length $name must be left out', async ({ response }) => {
  const raw = await rawResponseFor(response);
  expect(framing(raw)).toStrictEqual(CHUNKED_OK);
});

// A 0.6.0 client sends the map only.
test.each([
  { name: 'pairs', response: { headers: {}, header_pairs: [['transfer-encoding', 'chunked'], ['Content-Length', '2']] } },
  { name: 'map', response: { headers: { 'transfer-encoding': 'chunked', 'content-length': '2' } } },
])("the client's Transfer-Encoding in the $name must be left out", async ({ response }) => {
  const raw = await rawResponseFor(response);
  expect(framing(raw)).toStrictEqual(CHUNKED_OK);
});

test('a Content-Length that matches the body in bytes must go through', async () => {
  const raw = await rawResponseFor({ headers: {}, header_pairs: [['Content-Length', '3']], body: 'é!' });
  expect(framing(raw)).toStrictEqual({ status: '200', lines: ['Content-Length: 3'], rest: 'Ã©!' });
});

test("a HEAD response must keep the local service's Content-Length", async () => {
  const raw = await rawResponseFor(
    { headers: {}, header_pairs: [['Content-Length', '52341']], body: undefined }, undefined, 'HEAD',
  );
  expect(framing(raw)).toStrictEqual({ status: '200', lines: ['Content-Length: 52341'], rest: '' });
});

test.each([
  { name: 'sent twice with different values', pairs: [['Content-Length', '5'], ['Content-Length', '99']] },
  { name: 'that is no number', pairs: [['Content-Length', '5x']] },
])('a Content-Length $name must be left out of a HEAD response', async ({ pairs }) => {
  const raw = await rawResponseFor(
    { headers: {}, header_pairs: pairs, body: undefined }, undefined, 'HEAD',
  );
  expect(framing(raw)).toStrictEqual({ status: '200', lines: [], rest: '' });
});

test.each([
  { method: 'HEAD', status: 200 },
  { method: 'HEAD', status: 304 },
  { method: 'GET', status: 304 },
])('a $status without a Content-Length must get none on a $method', async ({ method, status }) => {
  const raw = await rawResponseFor({ status, headers: {}, body: undefined }, undefined, method);
  expect(framing(raw)).toStrictEqual({ status: String(status), lines: [], rest: '' });
});

test("a 304 must keep the local service's Content-Length", async () => {
  const raw = await rawResponseFor(
    { status: 304, headers: {}, header_pairs: [['Content-Length', '52341']], body: undefined },
  );
  expect(framing(raw)).toStrictEqual({ status: '304', lines: ['Content-Length: 52341'], rest: '' });
});

// --- Rejected responses ---

test("a 502 for an invalid header must keep the host's headers and none of the response's", async () => {
  const raw = await rawResponseFor(
    {
      headers: {},
      header_pairs: [['Set-Cookie', 'a=1'], ['Content-Length', '2'], ['Bad Name', 'x']],
    },
    (res) => res.setHeader('X-Powered-By', 'Express'),
  );
  expect(framing(raw)).toStrictEqual({
    status: '502',
    lines: ['Transfer-Encoding: chunked'],
    rest: '1c\r\ninvalid response from client\r\n0\r\n\r\n',
  });
  expect(headerLines(raw).filter((l) => /^(set-cookie|x-powered-by):/i.test(l))).toStrictEqual([
    'X-Powered-By: Express',
  ]);
});

/** What the caller gets for `request`, and what `res.end` threw, from a host whose server rejects
 * a body where HTTP allows none. `res.end` is retried without a body, so the exchange ends even
 * when it threw. A client for `svc` answers with `response`; with none, no client is connected. */
async function strictHostExchange(
  request: string,
  response?: Record<string, unknown>,
): Promise<{ status: string; rest: string; thrown: unknown[] }> {
  const thrown: unknown[] = [];
  const port = await startServer(
    { secret: 's', timeoutMs: 5000, maxBodySize: 2 },
    (res) => {
      const end = res.end.bind(res);
      res.end = ((body?: string | Buffer) => {
        try {
          return end(body);
        } catch (error) {
          thrown.push((error as NodeJS.ErrnoException).code);
          return end();
        }
      }) as typeof res.end;
    },
    { rejectNonStandardBodyWrites: true },
  );
  const ws = response && (await connectAndAuth(port, 's', 'svc'));
  ws?.on('message', (data) => {
    const { request_id } = JSON.parse(data.toString());
    ws.send(JSON.stringify({ type: 'response', request_id, headers: {}, ...response }));
  });
  const raw = await rawExchange(port, Buffer.from(request));
  ws?.close();
  const { status, rest } = framing(raw);
  return { status, rest, thrown };
}

const HEAD_X = 'HEAD /tunnel/svc/x HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n';

test.each([
  { name: 'a HEAD to an offline service', request: HEAD_X, response: undefined, status: '502' },
  {
    name: 'a HEAD whose response has an invalid header',
    request: HEAD_X,
    response: { status: 200, headers: { 'bad name': 'x' } },
    status: '502',
  },
  {
    name: 'a HEAD without a service name',
    request: HEAD_X.replace('svc/x', '/x'),
    response: undefined,
    status: '400',
  },
  {
    name: 'a HEAD over maxBodySize',
    request: HEAD_X.replace('\r\n\r\n', '\r\nContent-Length: 3\r\n\r\nabc'),
    response: undefined,
    status: '413',
  },
  { name: 'a 204 with a body', request: HEAD_X.replace('HEAD', 'GET'), response: { status: 204, body: 'x' }, status: '204' },
  { name: 'a 304 with a body', request: HEAD_X.replace('HEAD', 'GET'), response: { status: 304, body: 'x' }, status: '304' },
])('$name must be answered without writing a body', async ({ request, response, status }) => {
  expect(await strictHostExchange(request, response)).toStrictEqual({ status, rest: '', thrown: [] });
});

// --- Response body handling ---

test('handles base64-encoded response body', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: {},
        body: Buffer.from('binary content here').toString('base64'),
        body_encoding: 'base64',
      }));
    }
  });

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/binary`);
  expect(resp.status).toBe(200);
  expect(await resp.text()).toBe('binary content here');
  ws.close();
});

test('handles empty response body', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 204,
        headers: {},
      }));
    }
  });

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/no-content`);
  expect(resp.status).toBe(204);
  ws.close();
});

test('handles non-200 status codes', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 404,
        headers: {},
        body: 'not found',
      }));
    }
  });

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/missing`);
  expect(resp.status).toBe(404);
  expect(await resp.text()).toBe('not found');
  ws.close();
});

// --- Request body handling ---

test('handles request with no body', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: {},
        body: `body is: ${msg.body ?? 'undefined'}`,
      }));
    }
  });

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/nobody`);
  expect(resp.status).toBe(200);
  expect(await resp.text()).toBe('body is: undefined');
  ws.close();
});

test('handles large request body', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: {},
        body: `length: ${msg.body?.length ?? 0}`,
      }));
    }
  });

  const largeBody = 'x'.repeat(100_000);
  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/big`, {
    method: 'POST',
    body: largeBody,
  });
  expect(resp.status).toBe(200);
  expect(await resp.text()).toBe('length: 100000');
  ws.close();
});

test('body over maxBodySize must be answered 413 and never forwarded', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000, maxBodySize: 100 });
  const ws = await connectAndAuth(port, 's', 'svc');
  const forwarded: string[] = [];
  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') forwarded.push(msg.path);
    ws.send(JSON.stringify({
      type: 'response', request_id: msg.request_id, status: 200, headers: {}, body: 'ok',
    }));
  });

  const over = await fetch(`http://127.0.0.1:${port}/tunnel/svc/over`, {
    method: 'POST',
    body: 'x'.repeat(101),
  });
  const atLimit = await fetch(`http://127.0.0.1:${port}/tunnel/svc/at-limit`, {
    method: 'POST',
    body: 'x'.repeat(100),
  });

  expect([over.status, await over.text(), atLimit.status, forwarded]).toStrictEqual(
    [413, 'request body too large', 200, ['at-limit']],
  );
  ws.close();
});

test('upload past maxBodySize must get 413 before it ends, then the connection closes', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000, maxBodySize: 100 });
  const ws = await connectAndAuth(port, 's', 'svc');

  const req = httpRequest({ port, host: '127.0.0.1', method: 'POST', path: '/tunnel/svc/up' });
  req.on('error', () => {});
  const closed = new Promise((resolve) => req.on('close', resolve));
  const response = new Promise<IncomingMessage>((resolve) => req.on('response', resolve));
  req.write('x'.repeat(101)); // never ended: the server must not wait for the rest
  const resp = await response;
  resp.resume();

  expect([resp.statusCode, resp.headers.connection]).toStrictEqual([413, 'close']);
  await closed;
  ws.close();
});

// --- Multiple concurrent requests ---

test('handles multiple concurrent requests', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');
  echoClient(ws);

  const results = await Promise.all([
    fetch(`http://127.0.0.1:${port}/tunnel/svc/one`).then(r => r.text()),
    fetch(`http://127.0.0.1:${port}/tunnel/svc/two`).then(r => r.text()),
    fetch(`http://127.0.0.1:${port}/tunnel/svc/three`).then(r => r.text()),
  ]);

  expect(results).toContain('echo: GET /one');
  expect(results).toContain('echo: GET /two');
  expect(results).toContain('echo: GET /three');
  ws.close();
});

// --- WebSocket auth ---

test('auth rejection over WebSocket', async () => {
  const port = await startServer({ secret: 'correct' });
  const ws = await connectClient(port);

  ws.send(JSON.stringify({ type: 'auth', token: 'wrong', service: 'svc' }));
  const resp = await waitForMessage(ws);
  const parsed = JSON.parse(resp);
  expect(parsed.type).toBe('auth_error');
  expect(parsed.message).toContain('invalid token');
  ws.close();
});

// --- The pre-auth message cap (Q9, docs/questions/closed/Q9-response-size-limit.md) ---

// The core's protocol::MAX_AUTH_MESSAGE_SIZE.
const MAX_AUTH_MESSAGE_SIZE = 8 * 1024;

/** A valid auth message for "svc" with secret "s", padded with an extra field to exactly `len` bytes. */
function paddedAuth(len: number): string {
  const unpadded = JSON.stringify({ type: 'auth', token: 's', service: 'svc', pad: '' }).length;
  return JSON.stringify({ type: 'auth', token: 's', service: 'svc', pad: 'x'.repeat(len - unpadded) });
}

/** Sends `data` as a new connection's first message; resolves with the server's first reply, or null if it closes instead. */
async function firstReplyTo(port: number, data: string | Buffer): Promise<string | null> {
  const ws = await connectClient(port);
  const reply = new Promise<string | null>((resolve) => {
    ws.once('message', (msg) => resolve(msg.toString()));
    ws.once('close', () => resolve(null));
  });
  ws.send(data);
  return reply;
}

test('auth message over the pre-auth cap must close the connection and register nothing', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });

  const reply = await firstReplyTo(port, paddedAuth(MAX_AUTH_MESSAGE_SIZE + 1));

  expect(reply).toBe(null);
  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/x`);
  expect(resp.status).toBe(502);
});

test('binary message over the pre-auth cap must close the connection', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });

  const reply = await firstReplyTo(port, Buffer.alloc(MAX_AUTH_MESSAGE_SIZE + 1));

  expect(reply).toBe(null);
});

/** A raw TCP client past the WebSocket handshake, which never answers a close frame. */
async function rawWebSocket(port: number): Promise<Socket> {
  const socket = connect(port, '127.0.0.1');
  socket.write([
    'GET /ws HTTP/1.1',
    'Host: 127.0.0.1',
    'Upgrade: websocket',
    'Connection: Upgrade',
    'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==',
    'Sec-WebSocket-Version: 13',
    '', '',
  ].join('\r\n'));
  let head = '';
  await new Promise<void>((resolve) => {
    const onData = (chunk: Buffer) => {
      head += chunk.toString('latin1');
      if (head.includes('\r\n\r\n')) {
        socket.off('data', onData);
        resolve();
      }
    };
    socket.on('data', onData);
  });
  expect(head.startsWith('HTTP/1.1 101')).toBe(true);
  return socket;
}

/** One masked text frame (mask key 0, so the payload goes as is), for payloads of 126 to 65535 bytes. */
function textFrame(payload: string): Buffer {
  const data = Buffer.from(payload);
  const header = Buffer.from([0x81, 0x80 | 126, data.length >> 8, data.length & 0xff, 0, 0, 0, 0]);
  return Buffer.concat([header, data]);
}

test('oversized pre-auth message must get the socket destroyed, not a close handshake', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const socket = await rawWebSocket(port);
  const first = new Promise<string>((resolve) => {
    socket.once('data', () => resolve('data before the socket closed'));
    socket.once('close', () => resolve('closed'));
  });

  socket.write(textFrame(paddedAuth(MAX_AUTH_MESSAGE_SIZE + 1)));

  expect(await first).toBe('closed');
});

test('auth message of exactly the pre-auth cap must be accepted', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });

  const reply = await firstReplyTo(port, paddedAuth(MAX_AUTH_MESSAGE_SIZE));

  expect(JSON.parse(reply ?? '{}').type).toBe('auth_ok');
});

test('response of several MB after auth must go through', async () => {
  const bodySize = 8 * 1024 * 1024;
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');
  ws.on('message', (data) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({
        type: 'response',
        request_id: msg.request_id,
        status: 200,
        headers: {},
        body: 'x'.repeat(bodySize),
      }));
    }
  });

  const resp = await fetch(`http://127.0.0.1:${port}/tunnel/svc/big`);

  expect(resp.status).toBe(200);
  expect((await resp.arrayBuffer()).byteLength).toBe(bodySize);
  ws.close();
});

// --- WebSocket upgrade filtering ---

test('rejects upgrade on non-ws path', async () => {
  const port = await startServer({ secret: 's' });

  const ws = new WebSocket(`ws://127.0.0.1:${port}/not-ws`);
  const error = await new Promise<Error>((resolve) => {
    ws.on('error', resolve);
  });
  expect(error).toBeDefined();
});

// --- Custom options ---

test('custom tunnel prefix', async () => {
  const port = await new Promise<number>((resolve) => {
    const { handleRequest, handleUpgrade } = createOutpunchMiddleware({
      secret: 's',
      timeoutMs: 5000,
      tunnelPrefix: '/api/proxy',
    });

    httpServer = createServer((req, res) => {
      if (!handleRequest(req, res)) {
        res.writeHead(404);
        res.end('not found');
      }
    });
    httpServer.on('upgrade', (req, socket, head) => {
      handleUpgrade(req, socket, head);
    });
    httpServer.listen(0, '127.0.0.1', () => {
      resolve((httpServer!.address() as any).port);
    });
  });

  const ws = await connectAndAuth(port, 's', 'svc');
  echoClient(ws);

  // Default prefix should not work
  const resp1 = await fetch(`http://127.0.0.1:${port}/tunnel/svc/test`);
  expect(resp1.status).toBe(404);

  // Custom prefix should work
  const resp2 = await fetch(`http://127.0.0.1:${port}/api/proxy/svc/test`);
  expect(resp2.status).toBe(200);
  expect(await resp2.text()).toBe('echo: GET /test');

  ws.close();
});

test('custom ws path', async () => {
  const port = await new Promise<number>((resolve) => {
    const { handleRequest, handleUpgrade } = createOutpunchMiddleware({
      secret: 's',
      wsPath: '/custom-ws',
    });

    httpServer = createServer((req, res) => {
      if (!handleRequest(req, res)) {
        res.writeHead(404);
        res.end();
      }
    });
    httpServer.on('upgrade', (req, socket, head) => {
      if (!handleUpgrade(req, socket, head)) {
        socket.destroy();
      }
    });
    httpServer.listen(0, '127.0.0.1', () => {
      resolve((httpServer!.address() as any).port);
    });
  });

  // Default /ws should fail
  const ws1 = new WebSocket(`ws://127.0.0.1:${port}/ws`);
  const err = await new Promise<Error>(resolve => ws1.on('error', resolve));
  expect(err).toBeDefined();

  // Custom path should work
  const ws2 = await connectClient(port, '/custom-ws');
  ws2.send(JSON.stringify({ type: 'auth', token: 's', service: 'svc' }));
  const resp = await waitForMessage(ws2);
  expect(JSON.parse(resp).type).toBe('auth_ok');
  ws2.close();
});

// --- connection lifecycle and backpressure ---

test('stale disconnect does not remove newer connection', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const oldWs = await connectAndAuth(port, 's', 'svc');
  const newWs = await connectAndAuth(port, 's', 'svc');
  echoClient(newWs);

  await new Promise<void>((resolve) => {
    oldWs.once('close', () => resolve());
    oldWs.close();
  });
  await new Promise((r) => setTimeout(r, 100));

  const res = await fetch(`http://127.0.0.1:${port}/tunnel/svc/hello`);
  expect(res.status).toBe(200);
  newWs.close();
});

test('slow-reading client does not lose requests', async () => {
  const requests = 200;
  const port = await startServer({ secret: 's', timeoutMs: 10000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  let received = 0;
  ws.on('message', (data) => {
    if (JSON.parse(data.toString()).type === 'request') received++;
  });
  ws.pause();

  const body = 'x'.repeat(256 * 1024);
  const controller = new AbortController();
  for (let i = 0; i < requests; i++) {
    fetch(`http://127.0.0.1:${port}/tunnel/svc/upload`, {
      method: 'POST',
      body,
      signal: controller.signal,
    }).catch(() => {});
  }

  await new Promise((r) => setTimeout(r, 1000));
  ws.resume();

  expect(await eventually(10000, async () => received === requests)).toBe(true);
  controller.abort();
  ws.close();
}, 15000);

// F5 in spec/FINDINGS.md. The client keeps reading, slowly: each write finishes well within the
// request timeout (so F7's write timeout never fires), but requests queued behind the others time
// out before their turn.
test('timed-out requests must not be delivered to a client that reads slowly', async () => {
  const requests = 200;
  const port = await startServer({ secret: 's', timeoutMs: 500 });
  const ws = await connectAndAuth(port, 's', 'svc');

  let received = 0;
  ws.on('message', (data) => {
    if (JSON.parse(data.toString()).type === 'request') received++;
    ws.pause();
    setTimeout(() => ws.resume(), 25);
  });

  const body = 'x'.repeat(256 * 1024);
  const statuses = await Promise.all(
    Array.from({ length: requests }, () =>
      fetch(`http://127.0.0.1:${port}/tunnel/svc/upload`, { method: 'POST', body }).then((r) => r.status),
    ),
  );
  expect(statuses.every((s) => s === 504)).toBe(true);
  await new Promise((r) => setTimeout(r, 2000));

  // Requests written before their timeout still arrive: about 20 in 500 ms at this pace, plus what
  // the socket buffers hold (about 60 on macOS CI). Without the check, all 200 arrive.
  expect(received).toBeGreaterThan(0);
  expect(received).toBeLessThan(requests / 2);
  ws.close();
}, 15000);

// F7 in spec/FINDINGS.md.
test('client that stops reading must be disconnected after a write waits past the timeout', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 500 });
  const ws = await connectAndAuth(port, 's', 'svc');
  ws.pause();

  // Enough request bodies to fill the socket buffers of a client that does not read; each request
  // ends in 504 or 502 whether or not the write timeout fires, so their statuses prove nothing.
  const body = 'x'.repeat(256 * 1024);
  await Promise.all(
    Array.from({ length: 200 }, () =>
      fetch(`http://127.0.0.1:${port}/tunnel/svc/upload`, { method: 'POST', body }),
    ),
  );
  // Without the write timeout the service stays registered and requests time out (504).
  const unregistered = await eventually(5000, async () =>
    (await fetch(`http://127.0.0.1:${port}/tunnel/svc/x`)).status === 502);
  expect(unregistered).toBe(true);
  ws.terminate();
}, 15000);

test('server closes the socket of a replaced connection', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const oldWs = await connectAndAuth(port, 's', 'svc');
  const closed = new Promise<void>((resolve) => oldWs.once('close', () => resolve()));

  const newWs = await connectAndAuth(port, 's', 'svc');

  await expect(
    Promise.race([closed, new Promise((_, reject) => setTimeout(() => reject(new Error('old socket still open')), 1000))]),
  ).resolves.toBeUndefined();
  newWs.close();
});

/** Polls until check() holds or limitMs passes; returns whether it held. */
async function eventually(limitMs: number, check: () => Promise<boolean>): Promise<boolean> {
  const deadline = Date.now() + limitMs;
  while (Date.now() < deadline) {
    if (await check()) return true;
    await new Promise((r) => setTimeout(r, 50));
  }
  return false;
}

// R30 in spec/REQUIREMENTS.md.
test('silent client must be evicted after the idle timeout', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000, clientIdleTimeoutMs: 500 });
  const ws = await connectAndAuth(port, 's', 'svc');

  const evicted = await eventually(5000, async () =>
    (await fetch(`http://127.0.0.1:${port}/tunnel/svc/x`)).status === 502);
  expect(evicted).toBe(true);
  ws.terminate();
}, 10000);

// R31: the client's idle check counts the pong that answers its ping as a sign of life.
test("server must answer a client's ping with a pong", async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000 });
  const ws = await connectAndAuth(port, 's', 'svc');

  const ponged = new Promise<boolean>((resolve) => {
    ws.once('pong', () => resolve(true));
    setTimeout(() => resolve(false), 5000);
  });
  ws.ping();
  expect(await ponged).toBe(true);
  ws.terminate();
}, 10000);

test('client that only pings must stay registered', async () => {
  const port = await startServer({ secret: 's', timeoutMs: 5000, clientIdleTimeoutMs: 500 });
  const ws = await connectAndAuth(port, 's', 'svc');

  for (let i = 0; i < 20; i++) {
    ws.ping();
    await new Promise((r) => setTimeout(r, 100));
  }
  const delivered = new Promise<boolean>((resolve) => {
    ws.on('message', (data) => {
      if (JSON.parse(data.toString()).type === 'request') resolve(true);
    });
    setTimeout(() => resolve(false), 5000);
  });
  const controller = new AbortController();
  fetch(`http://127.0.0.1:${port}/tunnel/svc/x`, { signal: controller.signal }).catch(() => {});
  expect(await delivered).toBe(true);
  controller.abort();
  ws.terminate();
}, 10000);
