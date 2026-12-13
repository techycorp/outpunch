// A host app running the outpunch adapter, started as a child process by tests that check the
// host survives bad input. Prints {"port": n} on stdout once listening.
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { createOutpunchMiddleware } from '../../../js/server.ts';

const { handleRequest, handleUpgrade } = createOutpunchMiddleware({ secret: 's', timeoutMs: 5000 });

const server = createServer((req, res) => {
  if (!handleRequest(req, res)) {
    res.writeHead(404);
    res.end('not found');
  }
});

server.on('upgrade', (req, socket, head) => {
  if (!handleUpgrade(req, socket, head)) socket.destroy();
});

server.listen(0, '127.0.0.1', () => {
  const { port } = server.address() as AddressInfo;
  process.stdout.write(`${JSON.stringify({ port })}\n`);
});
