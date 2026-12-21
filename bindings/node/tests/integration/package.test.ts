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

  // dist/vite.d.ts imports vite's types; only users of `outpunch/vite` need vite installed. The
  // range spans the majors whose plugin API (configureServer, middlewares, httpServer) the plugin
  // uses, so projects on Vite 5-7 still install; tests run on the devDependency's Vite 8 only.
  it('vite must be an optional peer spanning Vite 5 to 8', () => {
    expect(manifest.peerDependencies?.vite).toBe('>=5.0.0 <9');
    expect(manifest.peerDependenciesMeta?.vite).toStrictEqual({ optional: true });
  });
});
