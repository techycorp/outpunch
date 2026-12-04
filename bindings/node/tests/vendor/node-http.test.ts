// Vendor test: facts about Node's http module that js/server.ts relies on. Not a test of our code.
// Run: just test-vendor (or npx vitest run --config vitest.vendor.config.ts).
import { test, expect } from 'vitest';
import { createServer, type OutgoingHttpHeaders } from 'node:http';
import type { AddressInfo } from 'node:net';

// Calls writeHead with the given arguments inside a real request; returns the error code it
// threw, or null.
async function writeHeadError(status: number, headers: OutgoingHttpHeaders): Promise<string | null> {
  let thrown: string | null = null;
  const server = createServer((_req, res) => {
    try {
      res.writeHead(status, headers);
    } catch (error) {
      thrown = (error as { code?: string }).code ?? 'no code';
      res.writeHead(500);
    }
    res.end();
  });
  await new Promise<void>((r) => server.listen(0, '127.0.0.1', () => r()));
  try {
    const { port } = server.address() as AddressInfo;
    await fetch(`http://127.0.0.1:${port}/`);
    return thrown;
  } finally {
    server.close();
  }
}

// Claim:    ServerResponse.writeHead throws ERR_HTTP_INVALID_STATUS_CODE for a status above 999, ERR_INVALID_CHAR for a header value with a newline, and ERR_INVALID_HTTP_TOKEN for a header name with a space
// Fails if: Node accepted the value (js/server.ts would forward it and need no catch), or threw a
//           different error
// Control:  a valid status and header do not throw
test('node writeHead must throw for an invalid status, header value or header name', async () => {
  expect(await writeHeadError(200, { 'x-ok': 'v' })).toBeNull();
  expect(await writeHeadError(1000, {})).toBe('ERR_HTTP_INVALID_STATUS_CODE');
  expect(await writeHeadError(200, { 'x-bad': 'a\nb' })).toBe('ERR_INVALID_CHAR');
  expect(await writeHeadError(200, { 'bad name': 'v' })).toBe('ERR_INVALID_HTTP_TOKEN');
}, 10000);
