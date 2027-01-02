# Implementation Contract Addendum

**Version:** 0.2.0 development contract · **Status:** Normative extension of the frozen v0.1.0 runtime contract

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

1. `.rsx` -> `.rs`; `rustc` remains the Rust compiler.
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

## 4. v0.2.0 development workflow

The v0.2.0 branch adds a development workflow without changing the v0.1.0
rendering architecture. `DEV_SERVER_SPEC.md` is normative for the host
development process, watcher, browser diagnostics, reload, root-level hot
replacement, and the production build.

The following rules are fixed for v0.2.0:

1. Only one new package is added: `solarix-cli`. Watcher, server, overlay,
   protocol, reload, and HMR remain modules in that host-only package.
2. `solarix new` creates a one-package consumer scaffold and `cargo run` is
   the only canonical development command after scaffolding.
3. The same `.rsx` source is compiled for native SSR and the WASM client by
   the same compiler generation.
4. A failed build never replaces the last known-good generation with partial
   assets. Generations are hashed and published atomically.
5. Diagnostics are structured, source-located where possible through a
   generated-Rust-to-`.rsx` map, and visible in both terminal and overlay.
6. The public supervisor owns the public port and swaps a health-checked SSR
   child on an internal loopback port.
7. Reload and hot replacement dispose the old root scope before activating the
   new generation. No stale listener, effect, range, callback, or WASM
   instance may remain active.
8. v0.2.0 hot replacement is root-scoped and does not preserve component
   identity, list identity, signals, memos, props, `Children`, or arbitrary
   state. There is no automatic HMR state serialization.
9. Development uses the versioned `solarix-dev/v1` JSON WebSocket protocol.
10. Development endpoints and diagnostics are excluded from production builds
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
13. Client-side routing is authorized for v0.2.0 as specified in
    `ROUTER_SPEC.md`: native `<Router>`, `<Route path="/">`, `<Link href="/">`,
    `use_params()`, `use_query()`, and `navigate()` in `.rsx`. SSR renders the
    route matching the request path; the client hydrates and takes over. Page
    swaps reuse dynamic ranges with stable anchors; no page state survives a
    route change. The development server falls back unknown paths to the
    `index.html` shell for client-side routing.

The coordinated package release is `0.2.0` for all six packages. The complete
v0.2.0 release gates must pass before publication. The browser
may retain an internal compiled WASM module; only active instances, closures,
listeners, effects, and root references are required to become inactive and
unreachable from the application.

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

## 5. Multi-file `.rsx` + CSS import (adendo v0.2.0)

The following capabilities are added to v0.2.0 without changing the runtime
contract version:

### 5.1 Multi-file `.rsx` import

- **Syntax**: `mod name; use name::Component;` in `.rsx` — no new syntax,
  uses native Rust modules.
- **Discovery**: starting from `[app] source` (e.g., `src/app.rsx`), the CLI
  resolves `mod name;` transitively to `<dir>/name.rsx` or `<dir>/name/mod.rsx`.
- **Output**: per-target mirror under `src/generated/{client,ssr}/` with entry
  at `mod.rs`; `include!("generated/client/mod.rs")` and
  `include!("../generated/ssr/mod.rs")` in scaffold templates.
- **Diagnostic `E-MOD-SOURCE`**: if `mod name;` is declared but neither
  `name.rsx` nor `name/mod.rsx` exists, actionable error with file/line/column.
- **Directory form**: `mod nav;` + `src/nav/mod.rsx` is supported.
- **Plain Rust file not copied**: `mod util;` without `util.rsx` (even if
  `src/util.rs` exists) → diagnostic `E-MOD-SOURCE`; workaround: convert to
  `.rsx` or declare from `src/client.rs`.
- **Determinism**: same source → same bytes; discovery order (depth-first,
  source order) preserved.

### 5.2 CSS import via `css!`

- **Syntax**: `css!("relative/path.css");` as a top-level item in `.rsx`,
  path relative to the `.rsx` file's directory.
- **Compile-time read**: content embedded in generated Rust.
- **Deduplication key**: CSS path relative to project root with `/`
  (e.g., `src/menu.css`).
- **HTML escaping in `<style>` context**: every `</` becomes `<\/` only at
  document assembly time.
- **Client injection**: `inject_styles(SOLARIX_STYLES)` in `mount()` and
  `hydrate()` — adopt/update/create by key, prune stale keys.
- **SSR/dev/production injection**: before `</head>` in document assemblers,
  `__SOLARIX_SSR_CONTENT__` token remains style-free (outside root).
- **HMR**: `.css` change → new generation → root HMR → `inject_styles`
  updates only changed content, no reload.
- **Watcher**: observes `.css` in addition to `.rsx`; changes trigger rebuild.
- **`solarix-c` single-file**: accepts `css!`, embeds `pub static __SOLARIX_CSS`
  (no injection pipeline).
- **Diagnostics `E-CSS-*`**: `E-CSS-SYNTAX`, `E-CSS-POSITION`, `E-CSS-FILE`,
  `E-CSS-PATH`, `E-CSS-BASE` with file/line/column/span.

### 5.3 Generated layout

```
src/generated/
├── client/
│   ├── mod.rs          # entry (app.rsx)
│   ├── menu.rs         # mod menu;
│   └── menu/
│       └── item.rs     # mod item;
├── ssr/
│   ├── mod.rs
│   ├── menu.rs
│   └── menu/
│       └── item.rs
└── styles.rs           # pub static SOLARIX_STYLES: &[(&str, &str)]
```

### 5.4 Contract documents updated

| Document | Change |
|---|---|
| `AGENTS.md` | §11.1 authorizes the two capabilities; §5 (compiler rules: `css!`, module decls) |
| `DEV_SERVER_SPEC.md` | `app.source` becomes tree root; watcher observes `.css`; head style injection; test gates |
| `COMPILER_SPEC.md` | `css!`, module decl reporting, styles in artifact |
| `DOM_RUNTIME_SPEC.md` | `inject_styles` (client): adopt/update/create by key, prune stale keys |
| `IMPLEMENTATION_PLAN.md` / `IMPLEMENTATION_QUESTIONNAIRE.md` | addendum registration (addendum prevails) |
| `MIGRATION_GUIDE_v0.2.0.md` | two `include!` swaps + `E-SCAFFOLD-STALE` detection |
| `RELEASE_NOTES_v0.2.0.md` | addendum note |
| `SOLARIX_ALL_SPECS.md` | regenerated via `scripts/generate-all-specs.sh` |

### 5.5 Scaffolded app migration

v0.2.0 **was not published** (crates.io only has 0.1.0) — no compatibility shim.
Scaffold `include!` paths change:
- `include!("generated/app_client.rs")` → `include!("generated/client/mod.rs")`
- `include!("../generated/app_ssr.rs")` → `include!("../generated/ssr/mod.rs")`

`solarix dev` detects stale includes and fails with diagnostic pointing to
`MIGRATION_GUIDE_v0.2.0.md` (code `E-SCAFFOLD-STALE`).

### 5.6 Additional test gates

- Compiler: compile-pass/fail fixtures — valid `css!`, missing file, invalid
  literal, nested `css!`, `mod` reported, style order/dedup in artifact,
  `solarix-c` output with `__SOLARIX_CSS`.
- CLI: transitive discovery (entry → menu → item), `name/mod.rsx` form,
  mirrored layout on both targets, `E-MOD-SOURCE` for `mod` without `.rsx`,
  aggregated `styles.rs`, out-of-project path rejected with span,
  stale-include detection post-migration, watcher fires on `.css`,
  dev/build shell contains `<style>` with key and escaping.
- SSR: `</style` escaping, deterministic order, body intact
  (styles never appear inside root).
- DOM (wasm): `inject_styles` — create, dedup, adopt equal, update different
  (HMR), prune stale key.
- E2E: scaffold with `menu.rsx` + `css!` runs via `cargo run`, SSR renders
  with style in head, client hydrates cleanly; editing `menu.css` triggers
  new generation; `solarix build` produces `target/solarix/build/index.html`
  with style tag.


## 6. v0.3.0 — `rsx!` proc macro

The v0.3.0 branch replaces `.rsx` file compilation with the `rsx!`
procedural macro while preserving the v0.1.0 runtime contract.

1. **Authoring**: markup is written inside `rsx! { ... }` in ordinary `.rs`
   files. `solarix-macros` generates client and SSR Rust inline via `#[cfg]`
   branches. `rustc` remains the Rust compiler; the macro is not a Rust parser.
2. **Legacy tools removed**: `.rsx` compilation, `css!`, `.rsx` module
   pre-passes, the `solarix-c` binary, and the `solarix-compiler` crate are
   removed. The CLI owns the small mirrored-source artifact types it needs.
3. **Slot IDs and markers**: deterministic depth-first `solarix:v1:*` IDs are
   assigned per `rsx!` invocation (component template), with identical marker
   sequences for client and SSR codegen. Nested component templates have their
   own ID spaces; hydration remains strict and root-scoped.
4. **CLI**: `solarix new`/`init` scaffold `src/app.rs` with `rsx!` and
   `source = "src/app.rs"`; the watcher observes `.rs` and `.css`; the tree
   pass mirrors `.rs` sources and discovers native `mod name;` declarations.
   No `solarix-c` binary or compiler crate exists.
5. **`SpreadProps`**: opt-in trait in `solarix::props`. `{...props}` on a
   native element emits a call to `::solarix::spread_props`; component prop
   spreading is not supported.
6. **Context/store**: `createContext`/`useContext` are owner/provider-scoped
   (no global registry, no `Send`/`Sync`), with default fallback when no
   provider is active. The client stores provider values in the provider's
   `OwnerScope` and drops them on disposal; SSR uses an RAII provider guard.
   `<ctx.Provider value={...}>` is the provider component form.
   `createStore` is a thin alias over `create_signal`.
7. **Out of scope**: fragments, keyed reconciliation, Suspense/streaming SSR,
   granular hydration, event delegation, native desktop/mobile, `Send`/`Sync`,
   automatic field-expanding prop spreading.
8. **Release**: all six packages release as coordinated `0.3.0`.

The complete v0.3.0 release gates must pass before publication. Existing v0.2.0
`.rsx` workflows are superseded; see `MIGRATION_GUIDE_v0.3.0.md`.
