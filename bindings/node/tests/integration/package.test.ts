import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

const manifest = JSON.parse(readFileSync(new URL('../../package.json', import.meta.url), 'utf8'));

describe('package.json', () => {
  // The addon is built with napi's `napi9` feature: Node-API 9 is in Node 18.17+, 20.3+ and 21+
  // (https://nodejs.org/api/n-api.html#node-api-version-matrix), stricter than js/server.ts's
  // `buffer.isUtf8` (18.14+, 19.4+: https://nodejs.org/api/buffer.html#bufferisutf8input).
  it('engines must name the oldest Node that loads the addon', () => {
    expect(manifest.engines?.node).toBe('^18.17.0 || >=20.3.0');
  });
});
