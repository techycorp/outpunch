// Bad input from a peer must not crash the host process. The adapter runs in a child process
// (tests/system/support/host.ts) so a crash shows as that process exiting, not as an error in the runner.
import { describe, it, expect, onTestFinished } from 'vitest';
import { spawn, type ChildProcess } from 'node:child_process';
import { once } from 'node:events';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { WebSocket } from 'ws';

const HOST_SCRIPT = fileURLToPath(new URL('./support/host.ts', import.meta.url));

type Host = { readonly port: number; readonly child: ChildProcess; readonly stderr: () => string };

async function startHost(): Promise<Host> {
  const child = spawn(process.execPath, [HOST_SCRIPT], { stdio: ['ignore', 'pipe', 'pipe'] });
  let stderr = '';
  child.stderr!.on('data', (chunk: Buffer) => { stderr += chunk.toString(); });
  onTestFinished(() => { child.kill(); });

  const exited = once(child, 'exit').then(() => {
    throw new Error(`host exited before listening:\n${stderr}`);
  });
  const [line] = await Promise.race([once(createInterface({ input: child.stdout! }), 'line'), exited]);
  return { port: JSON.parse(line as string).port, child, stderr: () => stderr };
}

function connect(port: number): Promise<WebSocket> {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`ws://127.0.0.1:${port}/ws`);
    ws.once('open', () => resolve(ws));
    ws.once('error', reject);
  });
}

async function connectAndAuth(port: number, service: string): Promise<WebSocket> {
  const ws = await connect(port);
  ws.send(JSON.stringify({ type: 'auth', token: 's', service }));
  const [reply] = await once(ws, 'message');
  expect(JSON.parse((reply as Buffer).toString()).type).toBe('auth_ok');
  return ws;
}

// Answers every tunnelled request with the given status and headers.
function respondWith(ws: WebSocket, status: number, headers: Record<string, string>): void {
  ws.on('message', (data: Buffer) => {
    const msg = JSON.parse(data.toString());
    if (msg.type === 'request') {
      ws.send(JSON.stringify({ type: 'response', request_id: msg.request_id, status, headers, body: 'x' }));
    }
  });
}

// Adds the host's stderr (a crash's stack trace) to a failure.
function withHostLog<T>(host: Host, step: Promise<T>): Promise<T> {
  return step.catch((error: Error) => {
    throw new Error(`${error.message}\nhost stderr:\n${host.stderr()}`);
  });
}

async function expectServing(host: Host): Promise<void> {
  const res = await withHostLog(host, fetch(`http://127.0.0.1:${host.port}/not-tunnelled`));
  expect(res.status).toBe(404);
  expect(host.child.exitCode, host.stderr()).toBeNull();
}

type BadResponse = { readonly name: string; readonly status: number; readonly headers: Record<string, string> };

const BAD_RESPONSES: readonly BadResponse[] = [
  { name: 'a status above 999', status: 1000, headers: {} },
  { name: 'a header value with a newline', status: 200, headers: { 'x-bad': 'a\nb' } },
  { name: 'a header name with a space', status: 200, headers: { 'bad name': 'v' } },
];

describe('host process', () => {
  it('must survive a text frame that is not valid UTF-8, sent before auth', async () => {
    const host = await startHost();
    const ws = await connect(host.port);

    ws.send(Buffer.from([0xff, 0xfe]), { binary: false });
    const [code] = await once(ws, 'close');

    expect(code).toBe(1007);
    await withHostLog(host, connectAndAuth(host.port, 'svc')).then((next) => next.close());
    await expectServing(host);
  }, 10000);

  it.each(BAD_RESPONSES)('must answer 502 when the client responds with $name', async ({ status, headers }) => {
    const host = await startHost();
    const ws = await connectAndAuth(host.port, 'svc');
    respondWith(ws, status, headers);

    const res = await withHostLog(host, fetch(`http://127.0.0.1:${host.port}/tunnel/svc/x`));

    expect(res.status).toBe(502);
    ws.close();
    await expectServing(host);
  }, 10000);
});
