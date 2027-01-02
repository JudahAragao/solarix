# Implementation Contract Addendum

**Version:** 0.4.0 development contract · **Status:** Normative extension of the frozen v0.1.0 runtime contract

## 1. Conflicts resolved

The existing plan/questionnaire establishes the architecture but leaves some operational behavior open. This addendum resolves the following without changing the product direction.

### 1.1 Public component syntax

The public syntax is JSX-like:

```rust
<Button disabled={props.disabled} primary={props.primary}>
    {props.label}
</Button>
```

Users MUST NOT write `Button(ButtonProps { ... })` as the public call-site syntax. That form is generated Rust only. Any plan/checklist wording suggesting component invocation through Rust expressions is superseded by this rule. Rust expressions remain valid inside `{...}` slots.

### 1.2 Props evaluation and ownership

Each prop expression MUST be evaluated exactly once, in source order. Non-`Copy` values move according to Rust rules. The compiler MUST NOT insert implicit `.clone()` calls, duplicate expressions, or hide ownership errors.

### 1.3 Children

`Children` is an owned, target-aware, one-shot rendering payload. It is not a VDOM and MUST NOT have unconditional `Clone`. Rendering consumes it once. v0.1.0 has no repeated-consumption mechanism; a consumer may render separate child payloads only by explicitly creating separate supported values.

### 1.4 Dynamic ranges

Every dynamic range has stable start/end anchors. Replacement removes only nodes between those anchors, preserves the anchors, inserts new output before the end anchor, and disposes the old range's resources. A range MUST NOT be rediscovered using stale child indexes or positional sibling assumptions.

### 1.5 Lifecycle

Each component instance owns a cleanup scope. Effects, listeners, nested components, and dynamic ranges register with it. Parent disposal recursively disposes descendants. If automatic ownership cannot be implemented, it must be explicitly marked incomplete; Solarix must not claim automatic cleanup.

### 1.6 Hydration

Hydration is strict by default. Validate markers, node kinds, element names, order, and range boundaries before attaching effects/listeners. Never clone a second tree or silently repair arbitrary DOM. Optional recovery is root-level client remount, explicitly configured and reported.

### 1.7 Panic policy

Native builds use `panic = "unwind"`. Owner guards and cleanup paths are tested
under native panic, and the panic remains observable. The browser target
`wasm32-unknown-unknown` cannot recover an arbitrary Rust panic: the runtime
must not advertise `catch_unwind` as a browser recovery mechanism. Recoverable
DOM, range and hydration failures use explicit `Result`/`JsValue` values, and
the hydration transaction disposes staged resources before returning the first
failure. The release profile is not `panic = "abort"`; this preserves native
cleanup while making the WASM limitation explicit. The hydration activation
boundary follows this policy: native activation panics remain observable after
cleanup, while `wasm32-unknown-unknown` cleans up and resumes the panic.
Recoverable client failures must be returned as `Result`/`JsValue` before
activation.

## 2. Fixed v0.1.0 invariants

1. `rsx! { ... }` expands into ordinary Rust via `solarix-macros`; `rustc` remains the Rust compiler. Source files are ordinary `.rs` files.
2. Two targets: client DOM and native SSR.
3. No Virtual DOM or tree diff.
4. Components execute once per instance.
5. Effects update exact text/attribute/property slots or bounded ranges.
6. Static nodes remain stable during ordinary updates.
7. Lists replace their entire range; no keyed reconciliation.
8. Every effect/listener/range belongs to an owner scope.
9. SSR and client share AST traversal, slot IDs, and marker semantics.
10. Hydration reuses existing DOM and reports mismatches.

## 3. v0.1.0 additional release gates

- Parser ambiguity fixtures for `<`, generics, turbofish, closures, macros, strings, comments, and lifetimes.
- Compile-fail tests for moved/reused props and duplicate `Children` consumption.
- Re-entrant effect and writes-during-flush tests.
- DOM identity tests proving effects never retarget siblings.
- Range tests proving anchors survive and old listeners/effects are disposed.
- Event capture/bubble/cancellation/cleanup tests.
- SSR/client marker parity and deterministic output tests.
- Hydration tests for missing, duplicate, reordered, wrong-kind, and extra nodes.
- Failed hydration must not leave active listeners or duplicate DOM.
- Native panic cleanup and recoverable WASM construction-error cleanup are both tested; arbitrary WASM Rust panic recovery is not promised.

Any MUST-level change requires updating the relevant spec, plan, questionnaire, examples, and tests in one change set.

## 4. v0.4.0 development workflow

The v0.4.0 branch implements the `rsx!` procedural macro workflow without
changing the v0.1.0 rendering architecture. `DEV_SERVER_SPEC.md` is normative
for the host development process, watcher, browser diagnostics, reload,
root-level hot replacement, and the production build.

The following rules are fixed for v0.4.0:

1. The workspace has six packages: `solarix-reactivity`, `solarix-ssr`,
   `solarix-macros`, `solarix-dom`, `solarix`, and `cargo-solarix`. There is no
   separate markup compiler crate or binary.
2. Markup is written inside `rsx! { ... }` in ordinary `.rs` files.
   `solarix-macros` generates client and SSR Rust inline via `#[cfg]` branches;
   `rustc` remains the Rust compiler.
3. `solarix new` creates a one-package consumer scaffold and `cargo run` is the
   only canonical development command after scaffolding. `solarix.toml
   [app] source` points to a `.rs` entrypoint.
4. `cargo-solarix` mirrors `.rs` sources into `src/generated/{client,ssr}/`,
   discovers native `mod name;` declarations transitively in depth-first
   source order, and reports `E-MOD-SOURCE` when a declared module has no `.rs`
   or `mod.rs` source. The watcher observes `.rs` and `.css` files.
5. A failed build never replaces the last known-good generation with partial
   assets. Generations are hashed and published atomically.
6. Diagnostics are structured, source-located where possible through identity
   source maps from mirrored lines to authored `.rs` spans, and visible in both
   terminal and overlay.
7. The public supervisor owns the public port and swaps a health-checked SSR
   child on an internal loopback port.
8. Reload and hot replacement dispose the old root scope before activating the
   new generation. No stale listener, effect, range, callback, or WASM
   instance may remain active.
9. Hot replacement is root-scoped and does not preserve component identity,
   list identity, signals, memos, props, `Children`, or arbitrary state. There
   is no automatic HMR state serialization.
10. Development uses the versioned `solarix-dev/v1` JSON WebSocket protocol.
    Development endpoints and diagnostics are excluded from production builds
    and bind to loopback by default, with an explicit token for the WebSocket.
11. The browser bootstrap exposes `mount`, `hydrate`, and `dispose`; hydration
    remains strict and never activates a partial root.
12. Development and production are separated at the file level: the scaffold's
    root `index.html` is a clean shell with no development code, the
    development server injects its bootstrap, overlay, and state payload at
    serve time, and `solarix build` resolves the same shell into
    `target/solarix/build/` with the mode selected by `solarix.toml [build]
    mode` (`ssr` default, which ships the production `solarix-ssr` binary;
    `static`, which prerenders and ships no binary). Development tokens left
    in the shell fail the build with an explicit diagnostic, and the build
    output must contain no development material.
13. Client-side routing is available as specified in `ROUTER_SPEC.md`: native
    `<Router>`, `<Route path="/">`, `<Link href="/">`, `use_params()`,
    `use_query()`, and `navigate()` in `rsx!`. SSR renders the route matching
    the request path; the client hydrates and takes over. Page swaps reuse
    dynamic ranges with stable anchors; no page state survives a route change.
    The development server falls back unknown paths to the `index.html` shell
    for client-side routing.
14. The coordinated package release is `0.4.0` for all six packages. The
    complete v0.4.0 release gates must pass before publication. The browser
    may retain an internal compiled WASM module; only active instances,
    closures, listeners, effects, and root references are required to become
    inactive and unreachable from the application.

### 4.1 Operational decisions

`dispose` releases the active root scope and all registered resources but does
not remove DOM. `unmount` performs `dispose` and removes the exact root node.
Root HMR calls `unmount` before loading the next generation. A new root is
active only after construction succeeds; a failed construction leaves the
container empty and the old resources disposed, then the browser falls back to
full reload.

Native effects execute immediately when created. Native writes outside a batch
flush synchronously; writes inside a batch flush when the outermost batch exits.
WASM writes schedule at most one microtask. `create_effect_deferred` creates an
inactive effect, `prime` performs its first tracked run without activating
future notifications, and `activate` enables future scheduling.

`EffectHandle::Drop` is idempotent disposal. Memos are eager, compute once at
creation, recompute in the scheduler, notify only after `PartialEq` changes,
and are owned by the active component scope when one exists.

Cleanup failures are collected while all remaining resources are attempted.
Native cleanup panics are returned as `ScopeDisposeError::CleanupPanicked`
after the cleanup pass; recoverable WASM construction failures are returned as
`Result<_, JsValue>` and arbitrary WASM panic recovery is not promised.

Text slots require `Display`. Native attributes use `bool` only for boolean
attributes and `Display` for string attributes; properties use the explicit
typed mappings in `DOM_RUNTIME_SPEC.md`. `Option`, unit, and arbitrary values
require an explicit user conversion.

The canonical root lifecycle is `mount`, `hydrate`, `dispose`, `unmount`.
Hydration sets `data-solarix-hydrated="solarix:v1"` only after activation;
rehydrating a marked root is an error. The marker and slot-manifest schema are
versioned by `solarix:v1`.

### 4.2 Context, spread, and markers

- `createContext`/`useContext` are owner/provider-scoped (no global registry,
  no `Send`/`Sync`), with default fallback when no provider is active. The
  client stores provider values in the provider's `OwnerScope` and drops them
  on disposal; SSR uses an RAII provider guard. `<ctx.Provider value={...}>`
  is the provider component form and lowers through the real
  `ContextProviderProps<T>` type on both targets.
- `SpreadProps` is an opt-in trait in `solarix::props`. `{...props}` on a
  native element emits a call to `::solarix::spread_props`; component prop
  spreading is rejected with `E-SPREAD-COMPONENT`. Supported value types are
  `bool`, `i32`, `String`, and `&'static str`; unsupported runtime value types
  fail explicitly instead of producing empty attributes.
- Slot IDs are deterministic depth-first `solarix:v1:*` IDs assigned per
  `rsx!` invocation (component template), with identical marker sequences for
  client and SSR codegen. Nested component templates have their own template
  ID spaces, and hydration resolves markers within the active hydration target;
  duplicate marker strings inside disjoint component/range scopes are resolved
  without ambiguity while duplicates inside one template scope remain errors.
- Native module trees and CSS assets use ordinary Rust files and includes;
  `cargo-solarix` mirrors `.rs` sources and serves assets without a separate
  markup transpiler.

### 4.3 Out of scope

Fragments, keyed reconciliation, Suspense/streaming SSR, granular hydration,
event delegation, native desktop/mobile, `Send`/`Sync`, and automatic
field-expanding prop spreading remain out of scope.

The complete v0.4.0 release gates must pass before publication. See
`MIGRATION_GUIDE_v0.4.0.md` for migration guidance.
