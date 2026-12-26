# JavaScript Server Adapters

## Strategy

The JavaScript server adapter wraps the Rust core (`outpunch` crate) via Napi-RS, keeping a single implementation of all tunnel logic. Framework-specific adapters are thin wrappers that delegate to a shared Node.js core.

## Architecture

```
outpunch (npm package)
├── Napi-RS bindings     →  OutpunchServer (handleRequest, createConnection, isPending), OutpunchConnection
├── http.Server adapter  →  /tunnel/* route handling, /ws upgrade, WS bridge (createOutpunchMiddleware)
├── vite plugin          →  configureServer hook → core
├── express middleware    →  app.use() → core            (planned)
├── fastify plugin       →  fastify.register() → core   (planned)
└── hono middleware       →  app.use() → core            (planned)
```

### Layer 1: Napi-RS Bindings (Rust → JS)

`OutpunchServer.handleRequest` takes plain types and returns a Promise of the response. `OutpunchConnection` wraps the core's [`Connection`](architecture.md#connection-based-websocket-interface): the adapter calls `pushMessage(text)` for each WS message, `heartbeat()` on every WebSocket ping or pong (so a pinging client is not evicted) and `close()` when the socket closes; `onMessage(callback)` gets the outgoing messages through a `ThreadsafeFunction`; `run()` returns a Promise that resolves when the connection ends.

### Layer 2: Node.js http.Server Adapter

Works at the raw `http.Server` level: `request` events for tunnel HTTP and `upgrade` events for WebSocket connections. This is the broadest abstraction because every Node.js framework sits on top of `http.Server`. Requests that are not the tunnel's pass through to the framework's normal handling.

### Layer 3: Framework Wrappers

Each wrapper is a few lines that hook into the framework's extension point and delegate to the http.Server adapter.

**Vite**: `configureServer` plugin hook provides access to the dev server's Connect middleware stack and the underlying `http.Server` for WebSocket upgrades.

**Express**: standard `app.use()` middleware for HTTP, plus `server.on('upgrade')` for WebSocket.

**Fastify**: `fastify.register()` plugin with route handlers and WebSocket support via `@fastify/websocket`.

**Hono**: `app.use()` middleware. Hono on Node.js runs on the standard `http.Server`.

## Why Napi-RS, Not Pure JS

The Rust core contains real concurrency logic. Reimplementing it in JS means a second implementation to maintain and test, with its own concurrency bugs.

Napi-RS keeps one implementation. The cost is cross-platform CI builds (automated by `@napi-rs/cli`) and the `ThreadsafeFunction` bridge for WebSocket connections. Users see a normal npm package — no build tools, no Rust toolchain, no node-gyp.

## Platform Builds

Napi-RS publishes precompiled binaries as platform-specific npm packages (`bindings/node/npm/`). The published `outpunch` package lists them as `optionalDependencies`, so npm installs only the one matching the user's OS and architecture. The release adds those pins at publish time; they are not in the checked-in `package.json`, because the platform packages for an unreleased version don't exist yet.

The release workflow builds each target on a native runner. This is the same approach used by SWC, Rspack, Rolldown, and Lightning CSS.

The package's public entry points are `outpunch` (the native binding plus `createOutpunchMiddleware`) and `outpunch/vite` (the Vite plugin), compiled from `js/*.ts` to CommonJS in `dist/`. Before publishing, the release installs the packed package into an empty project and loads both entry points through `require` and `import` (`bindings/node/scripts/package-smoke-test.sh`).

## Compatibility

| Runtime | Support | Notes |
|---------|---------|-------|
| Node.js | Full | Primary target, Node-API is the native interface |
| Bun | ~95% | Most Napi-RS packages work, edge cases remain |
| Deno | Partial | `deno_napi` compat layer, not fully reliable |

Napi-RS v3 supports WebAssembly compilation as a universal fallback for runtimes with incomplete Node-API support.
