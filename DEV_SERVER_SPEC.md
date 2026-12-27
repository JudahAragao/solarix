# Solarix v0.2.0 — Development Server and Build Workflow Specification

**Status:** normative development contract for the `v0.2.0` branch. The
runtime crates remain `0.1.0` until the implementation and release gates pass.

## 1. Purpose

The v0.2.0 development workflow makes a Solarix application usable locally
with one command while preserving the v0.1.0 runtime architecture:

- `.rsx` is still compiled to ordinary Rust;
- `rustc` remains responsible for Rust syntax, types, ownership, and borrows;
- the client still uses the real browser DOM;
- SSR still renders native HTML;
- there is still no Virtual DOM, tree diff, or implicit component re-execution.

The development workflow coordinates compilation, asset generation, SSR, the
local HTTP server, browser diagnostics, reload, and root-level hot replacement.
It is development tooling, not a production runtime guarantee.

## 2. Consumer experience

The generated or documented consumer application MUST support:

```bash
cargo run
```

from the application root. The command MUST start a host-side development
process, bind by default to `127.0.0.1`, and print the local URL. The default
port MAY be configured, but a failed bind MUST be reported with an actionable
error instead of silently selecting an unknown port.

The standalone CLI MAY expose the equivalent command:

```bash
cargo solarix dev
```

`cargo run` and `cargo solarix dev` MUST use the same build protocol and
diagnostic format. A project that does not use the generated application
scaffold MAY provide its own host binary, but it must not need to duplicate the
compiler, watcher, asset, or browser-reload protocol.

## 3. Development process architecture

The host development process has these explicit responsibilities:

1. **Supervisor:** owns shutdown, child processes, build generations, and
   failure reporting.
2. **Compiler stage:** compiles every changed `.rsx` source for the requested
   client and SSR targets.
3. **Rust/WASM stage:** compiles the generated client crate for
   `wasm32-unknown-unknown`.
4. **Binding stage:** runs the matching `wasm-bindgen` transformation and
   produces browser-loadable JavaScript and WASM assets.
5. **SSR stage:** builds or reloads the native server representation used for
   the initial HTML response.
6. **HTTP server:** serves the HTML, JavaScript, WASM, source diagnostics, and
   the development event endpoint.
7. **Browser bridge:** receives build success/failure events and performs a
   full reload or root-level hot replacement.

Each successful build receives a monotonically increasing generation ID. A
browser MUST ignore events from an older generation.

## 4. Build pipeline

For a source change, the supervisor MUST execute the following logical stages:

```text
.rsx / Rust / Cargo inputs
        ↓
solarix compiler: client + SSR generated Rust
        ↓
rustc: native SSR + wasm32 client
        ↓
wasm-bindgen: browser JS + .wasm
        ↓
atomic asset publication
        ↓
reload or hot replacement event
```

The client and SSR outputs MUST originate from the same supported `.rsx`
source and compiler version. A failed stage MUST NOT publish a partial
generation or replace the last known-good browser assets.

Generated files MUST be placed in a build-owned directory. A failed build may
leave diagnostics there, but it MUST NOT overwrite user-authored source or
claim that the failed generation is runnable.

The build integration MUST declare file dependencies for `.rsx`, Rust source,
`Cargo.toml`, `Cargo.lock`, `build.rs`, the Solarix configuration, and compiler
inputs. It MUST avoid rebuilding solely because an output file was regenerated.

## 5. Development configuration

The initial configuration file is `solarix.toml`. Defaults are equivalent to:

```toml
[dev]
host = "127.0.0.1"
port = 3000
open = false
reload = true
hmr = true
```

Unknown configuration keys MUST produce a diagnostic. Configuration values
must not change the structural contract of a component silently. In
particular, enabling development mode cannot enable fragments, keyed
reconciliation, implicit cloning, or a different hydration protocol.

## 6. File watcher

The watcher MUST:

- perform one initial build before serving the application;
- watch `.rsx`, Rust source, build scripts, Cargo manifests, lockfiles, and
  `solarix.toml`;
- ignore `.git`, `target`, generated asset directories, and temporary files;
- debounce a burst of filesystem events into one build generation;
- serialize builds so an older build cannot publish after a newer build;
- preserve the last known-good application while a new build fails;
- report the changed paths and build generation in the terminal.

The watcher MUST shut down child processes, sockets, and file handles
deterministically when the host process receives a normal termination signal.

## 7. Diagnostics and browser error overlay

Compiler, Cargo, linker, `wasm-bindgen`, and server errors MUST be normalized
into a versioned development diagnostic containing, when available:

- phase (`compiler`, `rustc`, `wasm-bindgen`, `server`, or `configuration`);
- stable error code or tool name;
- file path and source line/column;
- source excerpt and caret span;
- human-readable message;
- build generation and whether the previous generation remains active.

The development server MUST expose an event stream to the browser. WebSocket
is the reference transport and the protocol MUST include at least:

```text
build_started { generation }
build_succeeded { generation, assets }
build_failed { generation, diagnostics, active_generation }
reload { generation, reason }
hmr { generation, module, reason }
```

On `build_failed`, the browser MUST display a development-only overlay with
the diagnostics and MUST keep the last known-good application interactive when
possible. The overlay MUST be removable after a later successful build. Error
messages MUST NOT be injected into SSR HTML or enabled in production builds.

## 8. Reload and hot replacement

After a successful client build:

- full reload is the fallback and MUST be supported;
- root-level hot replacement SHOULD be the default when the browser bridge and
  generated module support it;
- an event from an older generation MUST be ignored;
- a replacement MUST dispose the old root scope, effects, listeners, ranges,
  and callbacks before activating the new root;
- the old WASM module and JavaScript closures MUST become unreachable after
  disposal;
- a failed replacement MUST leave the previous application or a clear error
  state, never a partially active tree.

Hot replacement is deliberately root-scoped in v0.2.0. It MUST NOT promise
stable component identity, keyed item identity, or preservation of arbitrary
signals. Explicitly registered serializable development state MAY be restored
after replacement; automatic serialization of all signals and props remains
forbidden. This keeps HMR compatible with one-shot `Children`, owner scopes,
strict hydration, and the no-reconciliation architecture.

The browser bridge MUST use an explicit root lifecycle:

```text
active root
  ↓ dispose
old resources released
  ↓ load/validate new generation
new root mounted or hydrated
```

It MUST never attach new effects or listeners before the new root has passed
its normal construction and hydration validation.

## 9. SSR and browser bootstrap

The development server MAY render the initial document through native SSR. If
SSR is enabled, the response MUST include the versioned state payload and
markers required by the existing hydration contract. The client MUST hydrate
the existing DOM rather than create a second tree.

If SSR is disabled, the browser bootstrap MUST mount into an explicit root
container. The two modes MUST be explicit in configuration; the client MUST
not guess based on whether a DOM node happens to be present.

The browser bootstrap MUST load only assets from the active build generation.
Asset publication is atomic, and cache-busting MUST prevent a new JavaScript
module from pairing with an older WASM binary.

## 10. Security and production boundaries

Development mode binds to loopback by default. Binding to a non-loopback
address requires explicit configuration and a visible warning. The diagnostic
event endpoint MUST not be exposed accidentally by a production server.

The error overlay, watcher, WebSocket endpoint, automatic reload, and HMR are
development-only features. Production builds MUST be able to exclude them and
must not expose compiler source paths or internal diagnostics to end users.

## 11. Required v0.2.0 tests

The implementation is not complete until tests cover:

- initial build and `cargo run` server startup;
- client and SSR generation from one `.rsx` source;
- WASM and `wasm-bindgen` asset publication;
- watcher debounce and ignored paths;
- stale-build suppression and atomic publication;
- compiler, Rust, linker, and configuration diagnostics;
- browser overlay display and recovery after a successful rebuild;
- full reload after a successful build;
- root-level hot replacement with disposal of old effects/listeners/ranges;
- failed replacement without partial activation;
- generation ordering and old-event rejection;
- SSR hydration after a development rebuild;
- loopback binding and production exclusion of dev endpoints.

## 12. Explicit v0.2.0 boundaries

This specification does not add a Virtual DOM, keyed reconciliation, fragments,
implicit signal serialization, production HMR, arbitrary module-level WASM
replacement, or component state preservation by inspecting private runtime
internals. Those capabilities require a separate contract decision.
