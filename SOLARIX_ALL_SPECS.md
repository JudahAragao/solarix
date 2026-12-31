# Solarix v0.2.0 — Complete Architecture Specifications

---
# Document: README.md
# Solarix

**Released contract:** v0.1.0 · **Development contract:** v0.2.0 · **Targets:** WASM client + native Rust SSR · **Edition:** Rust 2024

Solarix is a web UI library in Rust that compiles **`.rsx`** directly into the **real browser DOM** (via `wasm-bindgen` + `web-sys` in WebAssembly), without Virtual DOM. Its architecture is inspired by **SolidJS**: static HTML is cloned once via `<template>` and fine-grained reactivity (`create_signal` / `create_effect`) updates only the exact node that changed.

`.rsx` is Rust plus constrained JSX-like markup; `solarix-c` transpiles to `.rs`; `rustc` owns Rust typing and ownership.

Semantic HTML is emitted for the supported subset. The same `.rsx` can be
generated for native SSR and the WASM client; strict root validation and
generated activation after hydration are implemented for components,
one-shot children, dynamic text, direct events and non-keyed ranges.

## Specifications

These documents resolve the operational contracts while preserving the established architecture:

| Document | Responsibility |
|---|---|
| `IMPLEMENTATION_CONTRACT_ADDENDUM.md` | Reconciles existing plan/questionnaire and fixes normative decisions |
| `COMPILER_SPEC.md` | Rust/markup boundary, scanner, parser, AST, diagnostics, code generation |
| `COMPONENT_MODEL_SPEC.md` | Components, props, moves, ownership, `Children` |
| `REACTIVITY_SPEC.md` | Signals, effects, dependencies, borrow-safe notification |
| `SCHEDULER_SPEC.md` | Queue, flush, batching, writes during flush |
| `DOM_RUNTIME_SPEC.md` | Stable node references and slot binding |
| `DYNAMIC_RANGES_AND_LISTS_SPEC.md` | Conditional/list replacement and cleanup |
| `EVENTS_SPEC.md` | Event options, propagation, cancellation, listener lifecycle |
| `SSR_HYDRATION_SPEC.md` | SSR/client equivalence, markers, hydration, mismatch recovery |
| `MEMORY_LIFECYCLE_SPEC.md` | Scope tree, resource ownership, teardown |
| `DEV_SERVER_SPEC.md` | Development server, watcher, diagnostics, reload and HMR |
| `ROUTER_SPEC.md` | Client-side router: routes, params, query, navigation, SSR/hydration, dev fallback |

Read in that order. MUST/MUST NOT are normative.

The v0.1.0 runtime specs do not add fragments, keyed reconciliation, spread props, `rsx!`, streaming SSR, Suspense, global state, or multithreaded execution. The v0.2.0 client-side router is specified in `ROUTER_SPEC.md`.

The v0.2.0 development contract adds one host-only package, `solarix-cli`, and
a one-package consumer scaffold. It coordinates
`.rsx` compilation, native SSR, WASM/`wasm-bindgen` assets, a local HTTP
server, file watching, browser diagnostics, reload, and root-scoped hot
replacement. It does not change the runtime guarantees released in v0.1.0.

## License

Apache-2.0 (see `LICENSE`).

## Status

M1 complete. `solarix-reactivity` implements signals, effects, memos, `untracked`, `batch`, explicit effect disposal, and the scheduler (native synchronous adapter and WASM microtask adapter). `solarix-dom` implements template cloning, checked node navigation, text/attribute mutation, direct event listeners with cleanup, owner scopes, strict marker validation and non-keyed dynamic ranges.

M2 is operational for the counter vertical slice: the compiler output compiles
for WASM and runs in headless Chrome; native SSR output also compiles and
renders. M3 has a native SSR renderer, versioned explicit state collector,
shared marker protocol, strict root hydration and generated Axum interaction
tests using HTML emitted by the native server. Coverage includes components,
`Children`, conditional/list ranges, typed controls and nested mismatch
rejection. The compiler, runtime, range, SSR and hydration suites remain
limited to the documented subset. See `IMPLEMENTATION_PLAN.md` and
`RELEASE_NOTES.md` for the milestone plan and release limitations.

The v0.2.0 development workflow is implemented across the six packages at
`0.2.0`. The scaffold, watcher, atomic generation pipeline, SSR child
proxy, `solarix-dev/v1` protocol, browser diagnostics, reload, root HMR,
production-exclusion, and package/install flows are covered by the repository
gates (`scripts/verify-v020-e2e.sh`, `scripts/verify-v020-browser-e2e.sh`,
`scripts/verify-v020-production.sh`, `scripts/verify-v020-release.sh`,
`scripts/verify-v020-build.sh`, and `scripts/verify-v020-router.sh`).
The coordinated `0.2.0` release applies to all six packages. The repository
gates also include a `cargo publish --dry-run` publication rehearsal.

## Structure

```
crates/solarix-reactivity  # signals, effects, memos and scheduler (std only)
crates/solarix-dom         # clone_template, DOM navigation, events (web-sys)
crates/solarix-compiler    # CLI solarix-c: .rsx -> .rs (client + server)
crates/solarix-ssr         # HTML string generation on the server
crates/solarix             # meta-crate (re-exports)
crates/solarix-cli         # v0.2.0 host-only dev tooling
examples/counter-client    # generated WASM counter vertical slice
examples/counter-ssr       # generated native SSR vertical slice
examples/ssr-axum          # ui/server/client workspace layout
examples/todo-client       # generated WASM iteration/list vertical slice
examples/form-client       # generated WASM typed-form vertical slice
```

## v0.2.0 development workflow

Create a simple one-package application:

```bash
cargo install solarix-cli --version 0.2.0 --locked
solarix new my-app
cd my-app
cargo run
```

The generated application owns the compiler/build process, native SSR child,
WASM assets, local HTTP server, watcher, browser overlay, reload, and
root-scoped HMR. HMR disposes the old root and mounts the new generation; it
does not preserve arbitrary signals, props, component identity, list identity,
or `Children`.

Build the production output with:

```bash
solarix build
```

This writes `target/solarix/build/` in the mode from `solarix.toml` (`ssr` by
default: resolved shell, assets, and the production `solarix-ssr` binary;
`static`: prerendered document with no binary). The root `index.html` is a
clean shell — the development server injects its bootstrap at serve time, and
the build fails with an explicit diagnostic if development tokens remain.

## Client-side router

v0.2.0 includes a client-side router (`ROUTER_SPEC.md`). Declare routes
natively in `.rsx`:

```rust
<Router>
    <Route path="/" page={Home} />
    <Route path="/about" page={About} />
    <Route path="/post/:id" page={Post} />
    <Route path="*" page={NotFound} />
</Router>
```

Use `use_params()` for route parameters, `use_query()` for the query string,
`<Link href="/about">` for navigation, and `navigate("/about")` for
programmatic navigation. Page swaps dispose the previous page and mount the
new one; no page state survives a route change.

See `DEV_SERVER_SPEC.md`, `MIGRATION_GUIDE_v0.2.0.md`, and
`RELEASE_NOTES_v0.2.0.md` for the complete development contract and release
status.

## Examples (`.rsx` input)

### Counter

```rust
pub fn Counter() -> DomNode {
    let (count, set_count) = create_signal(0);

    return (
        <div class="box">
            <h1>Title</h1>
            <p>Value: {count.get()}</p>
            <button onClick={move |_event| set_count.update(|n| *n += 1)}>Add</button>
        </div>
    );
}
```

### Text input with explicit event-driven state update

```rust
use wasm_bindgen::JsCast;

pub fn Input() -> DomNode {
    let (name, set_name) = create_signal(String::new());

    return (
        <div>
            <label>Name:</label>
            <input
                value={name.get()}
                onInput={move |event| {
                    let target = event
                        .target()
                        .and_then(|node| node.dyn_into::<web_sys::HtmlInputElement>().ok())
                        .expect("input event target");
                    set_name.set(target.value());
                }}
            />
            <p>Hello, {name.get()}</p>
        </div>
    );
}
```

### Dynamic attributes

```rust
pub fn Button(props: ButtonProps) -> DomNode {
    return (
        <button
            class={if props.primary { "btn-primary" } else { "btn-secondary" }}
            disabled={props.loading}
            onClick={move |_| props.on_click()}
        >
            {props.label}
        </button>
    );
}
```

### List rendering (Rust iteration inside `{}`)

```rust
pub fn TodoList(props: TodoListProps) -> DomNode {
    return (
        <ul>
            {props.items.iter().map(|item| {
                let completed = item.completed;
                (
                    <li class={if completed { "done" } else { "" }}>
                        {item.text}
                    </li>
                )
            })}
        </ul>
    );
}
```

### Conditional rendering (Rust ternary inside `{}`)

```rust
pub fn Alert(props: AlertProps) -> DomNode {
    return (
        <div>
            {if props.show {
                <div class="alert">{props.message}</div>
            } else {
                <div></div>
            }}
        </div>
    );
}
```

> Note: dynamic text uses `Display`; boolean attributes require `bool`; string
> attributes use displayable values; typed DOM properties use the documented
> mapping. Event handlers (`onClick`, `onInput`, etc.) capture signals with
> `move` so they outlive the component function. The example is explicit event
> handling, not automatic two-way binding.

The compiler emits code that clones a `<template>`, navigates to the exact text node, wraps `{count.get()}` in a `create_effect` and attaches the click directly to the real DOM button. The component runs exactly once; each click updates only that text node.

## Targets

- Client: `wasm32-unknown-unknown` (single-threaded; `Rc<RefCell>`, no `Arc<Mutex>`)
- Server: native Rust (Axum)

---
# Document: IMPLEMENTATION_CONTRACT_ADDENDUM.md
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

---
# Document: COMPILER_SPEC.md
# Compiler Specification

## 1. Responsibility

`solarix-compiler` recognizes the constrained markup grammar embedded in Rust expression positions and emits ordinary Rust. It is not a full Rust parser or type checker. Rust expressions should be preserved verbatim; `rustc` validates their syntax, types, visibility, and ownership.

## 2. Parsing model

Use three scanner modes:

1. **Rust mode:** preserve ordinary Rust source while tracking lexical state and delimiter nesting.
2. **Markup mode:** parse tag names, attributes, children, closing tags, and self-closing syntax.
3. **Rust-expression mode:** after `{`, scan to its matching `}` and preserve the exact source slice.

The compiler MUST NOT interpret every `<` as markup.

## 3. Rust/markup boundary

Markup is entered only at a documented expression-start position. For v0.1.0, use a conservative whitelist of expression positions rather than attempting to support every possible Rust grammar location.

The normative whitelist is: immediately after the keywords `return`, `else`, or
`if`; and immediately after `{`, `(`, `[`, `;`, `,`, `=`, `=>`, or `|` (ignoring
whitespace and comments). The implementation must keep this list synchronized
with the scanner; markup outside it remains Rust or receives an ambiguity
diagnostic.

A `<` begins markup only if:
- the scanner is in an allowed expression-start position;
- the following tokens match a valid Solarix tag start;
- the complete opening element can be structurally parsed;
- the context is not a Rust comparison, generic argument, turbofish, or continuation of another expression.

Examples such as `a < b`, `Vec::<T>::new()`, generic bounds, and `foo::<A, B>()` remain Rust. The scanner diagnoses only structural ambiguities it can identify, such as an incomplete qualified path or a `<` that has neither a valid markup opening nor a complete Rust path/comparison. If neither interpretation can be proven, emit `E-AMBIGUOUS` instead of guessing; parentheses may be recommended.

## 4. Rust-aware balanced scanner

The scanner MUST handle nested `{}`, `()`, `[]`; normal/raw/byte strings; escaped quotes; char and byte-char literals; lifetimes; line comments; nested block comments; closures; macro token groups; `if/else`; `match`; and generic syntax containing `>`.

Delimiters inside strings/comments are inert. Preserve byte offsets and source spans. Regex-only brace matching is prohibited.

## 5. Grammar

```text
Markup          := Element
Element         := NativeElement | ComponentElement
NativeElement   := "<" HtmlName Attributes "/>"
                 | "<" HtmlName Attributes ">" Children "</" HtmlName ">"
ComponentElement:= "<" ComponentPath Props "/>"
                 | "<" ComponentPath Props ">" Children "</" ComponentPath ">"
Children        := (Text | RustSlot | Element)*
RustSlot        := "{" RustExpression "}"
Attribute       := Name | Name "=" StringLiteral
                 | Name "=" "{" RustExpression "}"
```

Native tags are lowercase HTML names. Custom components start uppercase; qualified paths such as `ui::Button` are supported. Opening and closing names must match. Void elements cannot have children. Spread syntax is unsupported.

Native attributes and custom props have separate validation paths. Duplicate attributes/props are errors. Event attributes apply only to native elements; event-looking component attributes are ordinary Rust props.

## 6. AST and source locations

Build a small source-located AST with element, component, text, and expression nodes. Every node/attribute has a span. Expression nodes retain their exact original source slice and byte range. The AST does not infer Rust expression types.

## 7. Code generation

- Slot IDs are sequential, deterministic, and assigned in depth-first source order per component template.
- Client and SSR use the same traversal and slot-ID algorithm across the whole compilation unit, so the same markup template produces identical marker IDs for both targets.
- Shared `.rsx` functions should keep one markup body and select the target-aware return type (for example a `#[cfg]`-gated `DomNode` type alias). Duplicating markup in separate client/SSR functions changes the slot sequence and breaks marker parity.
- Generated code uses fully qualified Solarix paths, not injected wildcard imports.
- Custom tags generate ordinary Rust function calls plus typed props struct literals; this is generated output, not public syntax.
- Identical source/options/compiler version produce deterministic output.

Diagnostics include file, line, column, span, error code, and actionable message. Diagnose malformed/mismatched tags, duplicate attributes, invalid props, unsupported spreads, void-element children, unterminated slots, ambiguous `<`, and unsupported expression result categories.

Unsupported expression result categories are diagnosed syntactically (code `E-UNSUPPORTED_EXPR`) with a message naming the category. The four categories are exhaustive for v0.1.0:

1. **Empty slot** — `{}` (only whitespace or nothing between the braces).
2. **Top-level assignment expression** — `{ x = y }`, where `=` is at nesting level 0 and is not part of `==`, `=>`, `>=`, `<=`, `!=`, and is not part of a `let`/`mut` declaration. Comparison operators are explicitly excluded.
3. **Unit-producing block** — the block's last statement ends in `;` with no final expression (`{ let a = 1; }`, `{ foo(); }`).
4. **Items-only block** — the top level consists solely of item declarations with no final expression (`{ fn f() {} }`, `{ struct S; }`, `{ use x; }`).

Type-level result categories (for example, type mismatches, trait bounds) are left to `rustc` per §1. Anything syntactically ambiguous is passed to `rustc` without diagnosis — there are no false positives.

## 8. Required tests

Comparison vs markup; generics/turbofish; nested closures; raw strings with hashes; char vs lifetime; nested comments; macros; `if`/`match`; qualified components; mismatched tags; void elements; duplicate props; deterministic client/SSR IDs; compile-pass and compile-fail fixtures.

The v0.2.0 compiler gate additionally verifies that generated Rust source maps
preserve the originating `.rsx` file and span for compiler diagnostics and
remap machine-readable `rustc` diagnostics when the generated location has a
mapping.

Full Rust parsing, macro expansion, arbitrary markup positions, fragments, spreads, and automatic ambiguity recovery are deferred.

## 9. v0.2.0 development integration

The compiler remains a deterministic `.rsx` to `.rs` transformation. The
development server may invoke the compiler library or the `solarix-c` binary,
but both paths MUST produce the same output for the same source, target,
compiler version, and options.

The development build MUST compile the same source generation for both
`Target::Client` and `Target::Ssr`. Compiler diagnostics are forwarded to the
development diagnostic protocol with their original file, span, code, and
message. A compiler failure MUST stop publication of that build generation.

For development diagnostics, the compiler MUST also be able to produce a
versioned source-map artifact. Entries use one-based line/column positions,
half-open generated intervals, and the original `.rsx` file plus source span.
The existing string-returning compile API remains available; the artifact API
is `compile_artifact`. Rust diagnostics are remapped through this map when a
generated interval has an entry. An unmapped diagnostic retains its generated
Rust location and is labeled as generated-code output. Byte offsets are used
internally and Unicode columns are reported as scalar-value columns.

The watcher and development server are not parser extensions. Development
mode MUST NOT broaden markup entry positions, accept unsupported syntax, or
turn compiler errors into browser runtime fallbacks.

## 10. v0.2.0 module and CSS directives

At top level of a `.rsx` file, the compiler recognizes two item-level
pre-passes before normal `.rsx` compilation:

- `css!("relative/path.css");` reads the stylesheet relative to the `.rsx`
  file directory, embeds it in the generated Rust, and records a `StyleEntry`
  in `CompileArtifact.styles` keyed by the project-relative path with `/`
  separators. Duplicate keys keep the first occurrence. Invalid syntax, nested
  position, missing files, and path escapes fail with `E-CSS-*` diagnostics
  carrying file, line, column, and span. The `solarix-c` single-file output
  embeds `pub static __SOLARIX_CSS` entries; the development pipeline injects
  styles from `SOLARIX_STYLES` instead.
- Top-level `mod name;` declarations are preserved as Rust and reported in
  source order in `CompileArtifact.modules`; the CLI resolves them to
  `<dir>/name.rsx` or `<dir>/name/mod.rsx` transitively in depth-first source
  order and reports `E-MOD-SOURCE` when no `.rsx` source exists.

CSS and module discovery are not parser extensions: markup entry positions,
AST rules, slot IDs, and generated Rust determinism are unchanged. The compiler
rejects a second `<Router>` in the same template root with
`E-ROUTE-MULTIPLE-ROUTERS`. An artifact carries both the generated code and
the source map entries used by the development pipeline.

---
# Document: COMPONENT_MODEL_SPEC.md
# Component, Props, and Children Specification

## 1. Component model

A component is an ordinary Rust function. It executes once when its instance is created/hydrated. Signal updates MUST NOT rerun the function; generated effects update exact targets.

## 2. Syntax and resolution

```rust
<Card title={props.title}>
    <p>{props.description}</p>
</Card>
```

`<Card>` resolves to `Card` + `CardProps`; `<ui::Card>` resolves to `ui::Card` + `ui::CardProps`. The compiler emits an ordinary function call and props struct literal. Rust name resolution and `rustc` remain authoritative.

## 3. Props ownership

Props are ordinary Rust structs/values, not runtime maps. No implicit clone, default, reactivity, or forwarding is generated.

### 3.1 Exactly-once evaluation

Each prop expression MUST be evaluated exactly once and in source order. The compiler must use temporaries or equivalent generated structure to prevent duplicate evaluation.

### 3.2 Move semantics

A non-`Copy` value passed by value is moved, just as in Rust:

```rust
let title = String::from("Hello");
<Card title={title} />
// `title` is moved; later use is rejected by rustc.
```

The compiler MUST NOT insert `.clone()` to conceal a move or make a program compile.

### 3.3 Borrowed and shared values

Borrowed props are allowed only while their lifetimes remain valid for the component and target. References to temporaries must be rejected by Rust or a targeted diagnostic. Values retained by effects should generally be owned or held through explicit shared handles such as `Rc<T>`.

If a component needs repeated access, it should borrow its field locally or explicitly use a shared owner. Capturing a non-`Copy` value in a `move` closure consumes it unless the user explicitly clones/shares it.

### 3.4 Reactivity

Ordinary props are snapshots. A prop containing `ReadSignal<T>` or `Memo<T>` can remain reactive because reads performed inside a generated effect are tracked. `String`, `bool`, and other ordinary values do not become reactive automatically.

## 4. Children

`Children` is an owned, target-aware rendering payload—not a VDOM and not a reconciliation tree.

- It is synthesized only when child content exists.
- The receiving props struct must declare `pub children: Children`.
- Passing children without that field is an error.
- Child order is preserved.
- Client representation owns child nodes and their cleanup scope.
- SSR representation owns safely composed output (or an equivalent structured writer payload).

### 4.1 One-shot consumption

`Children` is consumed once by default. `{props.children}` transfers it into the parent output. A second use is a Rust move error.

### 4.2 No unconditional Clone

Cloning children could duplicate listener/effect ownership or imply that a DOM node can be mounted in two places. Therefore `Children` MUST NOT implement unconditional `Clone` in v0.1.0.

v0.1.0 has no repeated-consumption mechanism. A consumer that needs the same
logical content in two places must explicitly construct two independent
`Children` payloads; `Children` itself is never cloned or replayed.

## 5. Component scope

Every invocation runs under a component owner scope. Effects, listeners, nested component scopes, and dynamic ranges register with it. Unmounting the component disposes descendants and their resources before releasing the root DOM range.

## 6. Target-specific output

Client components return WASM-only `DomNode`; SSR components return the native SSR output abstraction. The facade may expose target-specific aliases but must not make `DomNode` appear available on native builds. A compiling three-crate UI/server/client example is required.

## 7. Compile-fail tests

Moved prop reused; prop expression evaluated twice; children supplied without field; children consumed twice; invalid borrowed temporary; wrong target node type; unknown/missing fields.

Spread props, implicit defaults, automatic cloning, repeatable children factories, rerendering, and multiple roots are deferred.

---
# Document: REACTIVITY_SPEC.md
# Reactivity Runtime Specification

## 1. Model and API

Single-threaded `Rc`/`Weak`/`RefCell`; no `Send`/`Sync` promise and no DOM dependency.

```rust
create_signal<T: 'static>(value: T) -> (ReadSignal<T>, WriteSignal<T>);
ReadSignal<T: Clone>::get() -> T;
WriteSignal<T>::set(value: T);
WriteSignal<T>::update<F: FnOnce(&mut T)>(&self, f: F);
create_effect<F: FnMut() + 'static>(f: F) -> EffectHandle;
create_memo<T, F>(f: F) -> Memo<T>
where T: PartialEq + Clone + 'static, F: FnMut() -> T + 'static;
Memo<T: Clone>::get() -> T;
untracked(FnOnce() -> R) -> R;
batch(FnOnce() -> R) -> R;
EffectHandle::dispose();
```

## 2. Ownership graph

Signals own values and weak subscriber references. Effects own callbacks and dependency identities. Effects do not get strongly owned by signals. Component scopes own effect handles. Dead weak references are compacted.

## 3. Tracking

A thread-local active-effect context is installed/restored with an RAII guard. Tracked reads register the dependency. Before rerun, detach old subscriptions; new reads rebuild them.

A read clones/obtains the value under a short borrow, releases the borrow, then registers dependency. Never invoke user callbacks while holding signal/effect `RefCell` borrows.

## 4. Borrow-safe notification

Every write uses two phases:

**A. Mutate and snapshot:** acquire mutable signal borrow, update value, copy live weak subscriber handles, compact dead entries, release borrow.

**B. Schedule:** upgrade handles and enqueue/mark effects dirty outside the signal borrow. Never execute callbacks during notification.

The `update` closure runs while the value borrow is held (inherent to
`FnOnce(&mut T)`); the mutable borrow is released before subscribers are
notified. Recursive same-signal reads/writes from inside the closure are a
borrow error.

## 5. Effect execution

An effect cannot recursively execute itself. If invalidated while running, mark it for one later rerun. Multiple invalidations before execution coalesce. Before each run detach old dependencies; during run track new reads.

## 6. Memos

Recompute without holding the memo's internal borrow. Compute into a local, briefly compare/replace cache, release borrow, then notify downstream only if `PartialEq` differs.

## 7. Panic safety and disposal

On native targets, RAII restores tracking, running, batch, and scheduler state after unwind. The runtime must not retain a partially borrowed graph. `dispose()` is idempotent: mark disposed, detach dependencies, remove/skip queued work, and prevent future runs. `Drop` is best-effort; explicit disposal is normative. `wasm32-unknown-unknown` cannot recover an arbitrary Rust panic after it traps, so recoverable DOM/hydration construction failures must be represented as `Result`/`JsValue` rather than a panic.

The runtime also exposes deferred effect construction (`create_effect_deferred`),
explicit activation (`EffectHandle::activate`), and `prime` for hydration
transactions. `Memo::get` relies on the invariant that `create_memo` initializes
its cache before returning. `create_effect` runs synchronously on native and
creates an active effect. `create_effect_deferred` creates an inactive effect;
`prime` performs one tracked run without enabling future notifications, and
`activate` enables future scheduling. Dropping an `EffectHandle` calls the same
idempotent disposal path as `dispose`.

Memos are eager: the computation runs once during creation, then runs in the
scheduler when dependencies invalidate. A memo is registered with the current
owner when an owner exists. Downstream subscribers are notified only after the
cached value changes according to `PartialEq`.

## 8. Tests

Nested writes; effects writing other signals; self-invalidation; conditional dependency changes; dead weak refs; memo equality suppression; panic restoration; disposal while queued; disposal during parent teardown.

---
# Document: SCHEDULER_SPEC.md
# Scheduler Specification

## 1. Guarantees

The scheduler is deterministic, deduplicated, and non-recursive. Browser work flushes in a microtask. Native tests use a deterministic manual/synchronous adapter.

## 2. Effect states and queue

States: `Clean`, `Queued`, `Running`, `Disposed`.

`Clean -> Queued` on invalidation. Repeated invalidations while queued do nothing. Invalidation while running sets `rerun_requested`; it never recursively invokes the effect. FIFO order is based on first invalidation. An effect is present at most once in the queue. Queue entries must not keep disposed effects alive.

## 3. Flush algorithm

For each queued effect:
1. skip if disposed;
2. mark `Running`;
3. detach previous dependencies;
4. execute callback with tracking active;
5. restore tracking/running state through RAII;
6. if invalidated while running, enqueue once at the tail;
7. otherwise mark `Clean`.

New work produced during a flush is appended to the same outer flush and processed after already queued work, until the queue is empty or a safety budget is reached.

## 4. Writes during flush — normative policy

Writes during a flush do not recursively flush or interrupt the current callback. They enqueue affected effects at the FIFO tail of the current outer flush.

- Already queued effects keep their order.
- Multiple writes before an effect's turn coalesce.
- An effect invalidated while running is rerun once after it returns.
- There are no transaction snapshots: each read sees the current value at read time.
- Self-recursive stack execution is forbidden.

A configurable operation/iteration budget detects infinite reactive cycles.
Exceeding it aborts the flush with a diagnostic while queued work remains
queued; a subsequent flush repeats the diagnostic until the offending effect is
disposed. Work must not be silently dropped.

The default budget is `100_000` effect operations. Native `flush_pending()`
returns after recording the cycle diagnostic and leaves the queue intact
(`scheduler_error()` peeks it; `take_scheduler_error()` clears it); it does not
panic. WASM reports recoverable construction/scheduler errors through the
development diagnostic bridge (`globalThis.__solarix_scheduler_error`, shown
as the `E-SCHEDULER-CYCLE` overlay diagnostic by `solarix dev`, with a
`console.error` fallback) and never recursively flushes.

## 5. Batch

Nested batches increment depth. Writes enqueue but do not execute while depth > 0. When the outermost batch exits, request one flush. RAII restores depth during unwind. After panic, pending work remains safe or is cancelled under the documented panic policy; scheduler state must never be corrupted.

## 6. Browser and native adapters

WASM schedules at most one microtask for pending work. A write during a flush does not schedule a nested microtask; the current flush drains it. Native writes outside a batch flush synchronously; writes inside a batch flush when the outermost batch exits. Native tests expose deterministic `flush_pending()` and queue inspection, without wall-clock timing.

## 7. Panic policy

Native effect panics unwind the current flush. RAII restores tracking, running,
batch and scheduler state; the panic is not swallowed and remaining queued work
stays pending. Native tests cover this behavior.

If a native effect writes another signal during its initial run, the resulting
cross-effect work is appended to the current deterministic flush according to
the same FIFO rules; it is never executed recursively.

`wasm32-unknown-unknown` does not provide recoverable Rust unwinding: an
arbitrary Rust panic becomes a fatal trap in the browser. The WASM scheduler
therefore does not claim to catch or continue after arbitrary effect panics.
Public DOM/hydration construction failures that are expected to be recoverable
must return `Result`/`JsValue`; WASM tests cover cleanup for those error paths.

## 8. Ordering

FIFO by first invalidation is guaranteed. Global topological order across arbitrary effects is not. Use memos for derived values.

---
# Document: DOM_RUNTIME_SPEC.md
# DOM Runtime Specification

## 1. Principle

Effects MUST capture stable node identities during initial binding. They MUST NOT rediscover targets by positional traversal on every update.

## 2. Template creation

Compiler emits static HTML plus a deterministic slot manifest. Client creates a native `<template>`, sets static HTML, and deep-clones `template.content()`. `DOMParser` is not used in the normal template path.

## 3. Stable handles

Internal typed handles represent exact targets:

```rust
struct TextSlot { node: web_sys::Text, owner: ScopeId }
struct AttributeSlot { element: web_sys::Element, kind: AttributeKind, owner: ScopeId }
struct RangeSlot {
    parent: web_sys::Node,
    start: web_sys::Comment,
    end: web_sys::Comment,
    owner: ScopeId,
}
```

The initial resolver walks the known static template once in deterministic preorder and resolves markers/manifest entries. Effects capture these handles.

## 4. Why indexes are not runtime identity

Child indexes and `first_child`/`next_sibling` are acceptable during one-time binding because the template is static. They are fragile after dynamic insertions, nested components, or external mutations. Once resolved, updates use the captured `Text`, `Element`, or anchor references.

## 5. Slot manifest

Each entry includes template/component identity, slot ID, slot kind (`Text`, `Attribute`, `Property`, `Event`, `Range`), expected tag/node kind, marker/path identity, and source span. Resolver validates type and stores handle. Missing/wrong-kind slots are errors, never guessed.

The manifest is versioned by `solarix:v1`. Text slots use
`<!--solarix:v1:tN--><zero-width-text><!--solarix:v1:teN-->`; ranges and
component boundaries use `<!--solarix:v1:rsN-->` and
`<!--solarix:v1:reN-->`. IDs are unique within a root and allocated in
depth-first order. A manifest entry's generated path is a physical child-node
path used only during initial resolution; marker identity is the hydration
identity.

## 6. Mutation

Dynamic text targets a dedicated `Text` node bracketed by its versioned start/end markers (`tN`/`teN`). Hydration requires that text node to already exist; it never creates a missing text node. Dynamic attributes target the exact element. Boolean attributes use presence/absence. DOM properties use typed mappings, not blanket stringification. Fallible DOM operations return `Result`.

## 7. Typed properties

The initial v0.1.0 mapping covers string `value`, boolean `checked`, `disabled`, `selected`, `required`, `multiple`, and `readOnly`, plus native integer setters for `tabIndex`, `maxLength`, and `minLength`. Unsupported typed properties fail explicitly; they are not silently stringified.

## 8. External mutation

Arbitrary external DOM mutation is not reactive in v0.1.0. Once a managed node has been mounted, removing or reparenting it—even into another `DocumentFragment`—makes the handle stale; runtime reports an error and must not bind another node. A root exposes explicit `dispose()` and `unmount()` operations for deterministic teardown.

Generated fallible operations use `handle_result`: ordinary mounting reports a
JavaScript exception, while a hydration root records the first `Result` failure
for the root transaction. This prevents an expected structural/construction
failure from activating a partial hydrated tree.

## 9. Tests

Text updates only its node; sibling insertion never retargets effects; nested ranges preserve slot identity; detached handles report errors; attribute/property targets are correct; repeated mounts resolve deterministically.

## 10. v0.2.0 development replacement

Development hot replacement is root-scoped. Before a new generated client root
is activated, the current root MUST be disposed through the same public
ownership path used for ordinary unmounting. Disposal includes effects,
listeners, child scopes, range resources, callbacks, and DOM references.

The replacement MUST validate and construct the new root before exposing it as
active. A failed construction or hydration leaves no partially active new
root. The development bridge MUST NOT retarget old effects to new DOM nodes or
reuse stale slot handles.

Root replacement does not preserve component identity, keyed list identity,
signals, memos, props, `Children`, or arbitrary application state. No state
crosses the replacement boundary in v0.2.0.

The v0.2.0 development contract does not provide automatic state
serialization; signals, memos, props, `Children`, component identity, and list
identity are recreated on replacement. The generated client bootstrap exposes
`mount`, `hydrate`, and `dispose` operations through `wasm-bindgen`, and the
development bridge must call `dispose` before loading the next generation.

Root lifecycle is explicit: `mount` creates and appends a root, `hydrate`
adopts an existing root, `dispose` releases resources without removing DOM,
and `unmount` releases resources and removes the exact root node. Repeated
`dispose`/`unmount` is idempotent; `mount` and `hydrate` reject an already
active root. Hydration writes `data-solarix-hydrated="solarix:v1"` only after
all effects/listeners are activated successfully, and validates the optional
state payload/protocol before rendering.

## 11. Stylesheet injection

`inject_styles(styles: &[(&str, &str)])` manages compiler-embedded CSS in the
document `<head>`. For each `(key, css)` pair in order it adopts an existing
`<style data-solarix-css="key">` with equal content, updates it when content
differs (root HMR), or creates it when missing. After processing, it removes
`<style data-solarix-css>` elements whose key is not present. Generated
`mount` and `hydrate` call `inject_styles(SOLARIX_STYLES)`; a `.css` change
uses root HMR and updates styles without a page reload. Failures return `Err`.

---
# Document: DYNAMIC_RANGES_AND_LISTS_SPEC.md
# Dynamic Ranges and Lists Specification

## 1. Scope

Rust `if` expressions and iterator expressions are supported in dynamic child slots. v0.1.0 uses whole-range replacement, not keyed reconciliation.

## 2. Range representation

Each dynamic slot has stable start/end anchors under one parent. `RangeHandle` owns parent, anchors, slot identity, and the current child resource scope.

## 3. Replacement transaction

1. Evaluate the new expression and build pending output under a fresh scope.
2. Validate that anchors still share the expected parent and are correctly ordered.
3. Dispose old range scope.
4. Remove only nodes strictly between anchors.
5. Insert new nodes immediately before end anchor in source order.
6. Attach new scope to the range.
7. On preparation failure, dispose pending scope and leave old content intact.

Anchors are never removed during replacement. Never clear the parent or rediscover the range using a stale child index. If commit fails after old content removal, restore the previously removed nodes in their original order, dispose the pending scope, and report a failed update; never claim success.

## 4. Conditionals

Both branches must produce the supported node/range type. Switching branch disposes previous branch scope and mounts the new branch between the same anchors. Empty output leaves anchors adjacent.

## 5. Iterators

Render items in iterator order. On rerun, replace the whole range. Item components are recreated; old effects/listeners are disposed. Stable per-item identity and keyed moves are not promised. `key` has no special semantics unless it is an ordinary declared prop.

Each item gets a child scope. If building item N fails, dispose all pending item scopes; preserve old mounted range if failure happened before commit.

## 6. Re-entrancy

A range effect invalidating itself is queued for a later scheduler pass. It must not recursively replace its range during the current commit.

## 7. SSR/hydration

SSR emits matching start/end markers. Hydration validates and adopts existing nodes between anchors; it does not clone duplicate content. Fallible range preparation must dispose a pending scope and preserve the mounted range when construction fails.

## 8. Tests

Empty/one/many nodes; conditional transitions; list growth/shrink/reorder/empty; anchors retain identity; old listeners stop firing; old effects stop updating detached nodes; partial construction failure cleans up; nested ranges; hydration adopts existing nodes.

---
# Document: EVENTS_SPEC.md
# Events Specification

## 1. Model

Native element event attributes such as `onClick={...}` compile to direct DOM listeners. v0.1.0 does not use delegated events. Event-looking attributes on custom components are ordinary Rust props.

## 2. Listener descriptor

Internal descriptor contains event name, callback, capture, passive, once, prevent-default, stop-propagation, and owning scope. The public syntax may initially expose only `onEvent={closure}` with default options; unsupported modifiers must be rejected, not guessed.

## 3. Defaults

- `capture = false`
- `passive = false`
- `once = false`
- no implicit `prevent_default`
- no implicit `stop_propagation`

Solarix must not infer that submit/click should cancel browser defaults. Cancellation is explicit.

## 4. Propagation and cancellation

Preserve native DOM capture, target, and bubble semantics. `stopPropagation` stops further propagation; `stopImmediatePropagation` stops later listeners on the same target where supported. Passive listeners cannot prevent default; reject an incompatible passive + prevent-default configuration.

Handlers receive native `web_sys::Event` or a typed wrapper. Target casts remain explicit and fallible.

## 5. Listener ownership

`add_event_listener` returns an owning handle retaining the `Closure`, target, event name, and capture/options data. Disposal removes the exact listener and releases the closure. The owning component/range scope disposes it on unmount/replacement. Unconditional `Closure::forget()` is prohibited.

For `once`, update handle state after the browser removes the listener; later disposal remains idempotent and releases the closure.

## 6. Tests

Capture/bubble order; default prevention; passive constraints; stop propagation;
`stopImmediatePropagation` for later same-target listeners; once; unmount
cleanup; list replacement cleanup; closure release; signal updates inside
handlers.

The v0.1.0 public `.rsx` grammar exposes only `on` followed by a non-empty
ASCII event name, for example `onClick` and `onInput`. The runtime converts the
name to the browser event spelling using the documented lowercase mapping.
Capture/passive/once/prevent-default/stop-propagation options are runtime
descriptor fields, not implicit `.rsx` modifiers; unsupported modifier syntax
is rejected by the compiler. Handlers have type `FnMut(web_sys::Event) + 'static`.

---
# Document: SSR_HYDRATION_SPEC.md
# SSR and Hydration Specification

## 1. Guarantee

The same supported `.rsx` source compiles to client DOM and native SSR. The guarantee is structural equivalence for the documented shared subset, not identical runtime types.

Both backends consume the same AST/slot manifest and share element/attribute rules, escaping semantics, traversal order, slot IDs/kinds, range boundaries, and deterministic component invocation order.

## 2. Determinism

Hydratable output must not depend on independently generated random values, independent current-time reads, nondeterministic map iteration, environment branches that change structure, or unregistered server-only state. Environment-specific regions must be explicitly client-only or outside the hydration guarantee.

## 3. Escaping and state

Use context-appropriate escaping for text (`&`, `<`, `>`), quoted attributes (`&`, `<`, `>`, `"`, `'`), and JSON script payloads. Escape closing-script sequences safely. Never concatenate untrusted values as raw HTML. The compiler-generated SSR component return value (`String`) is the trusted output boundary: it contains only markup the compiler emitted, with application values escaped through `escape_text`/`escape_attr`. `TrustedHtml` is the explicit boundary for reviewed renderers that emit markup directly; untrusted text must pass through `escape_text`/`escape_attr` before entering either boundary. `Children::from_trusted_html` and `into_html` finalize already-rendered compiler output; they do not escape arbitrary application strings.

Only explicitly registered serializable state is emitted. Registration has a stable key, serializable value, and root/component scope. No automatic serialization of all signals or props. Duplicate keys/unsupported values are errors. The emitted payload is a versioned JSON envelope with `version` and an object-valued `values` member; the client validates script type, JSON syntax, envelope shape, and protocol version before activating hydration.

The public registration API is `StateCollector::register<T: Serialize>(key,
value)`. Keys are unique within one root and values are emitted in sorted-key
order. `read_hydration_state` validates the script element and returns a
`HydrationState`; `HydrationState::get<T: DeserializeOwned>(key)` performs
typed lookup and returns an explicit missing/type error. `hydrate_existing`
and `hydrate_existing_with_template` both validate the state payload before
rendering or activating any effect or listener. `TrustedHtml` is an owned
boundary for compiler-generated or reviewed renderer output; untrusted text
must pass through `escape_text`/`escape_attr` first.

## 4. Marker protocol

Markers are deterministic, sequential, depth-first, and scoped to one root. Marker IDs are unique within one hydration root; the compiler guarantees uniqueness per compilation unit by threading one slot counter through every fragment and component-children builder. They distinguish at least dynamic text slots (`tN` followed by a dedicated text node and `teN`), dynamic child ranges, and component/root boundaries where needed. Client and SSR use the same slot traversal algorithm. Marker schema has a version.

## 5. Hydration algorithm

1. Read/validate state payload and protocol version.
2. Resolve expected root and slot manifest.
3. Traverse existing DOM once to locate markers and expected elements.
4. Validate node kind, tag/namespace, marker identity/order, and range boundaries.
5. Build stable handles to existing nodes.
6. Adopt existing dynamic-range content.
7. Attach effects/listeners only after structural validation succeeds.
8. Mark root hydrated.

Hydration MUST reuse the exact server nodes and MUST NOT clone a second tree. No listener is attached before validation completes.

## 6. Mismatch taxonomy

Missing/duplicate marker; unexpected marker kind; wrong tag/namespace; wrong node kind; reordered markers; missing static node; unexpected extra node in strict region; incompatible state version; unsupported/nondeterministic region.

Diagnostic includes root/component identity, slot ID, expected vs actual node/marker, and source span when available.

## 7. Recovery

Strict failure is default: leave root unhydrated and report structured diagnostics. Optional recovery is explicit root-level client remount: dispose partial hydration resources, replace only the failed root container contents, mount once, and report hydration abandonment. No silent subtree patching or partial success.

The client API exposes `read_hydration_state()` for explicit state consumption
and `HydrationState::get(key)` for registered values. `diagnose_hydration_template`
returns a structured `HydrationDiagnostic` without activating the root. During a
generated transaction, `handle_result` records the first recoverable failure;
listeners and effects are activated only when the complete render succeeds.

## 8. Tests

Marker parity; escaping; safe JSON; deterministic output; successful hydration preserves node object identity; missing/duplicate/reordered/wrong-kind/extra nodes; state version mismatch; no listeners on failed validation; explicit remount; no duplicate DOM.

## 9. v0.2.0 development reload

The development server may request a new SSR/client generation after a source
change. A successful generation MUST use one compiler version and one marker
protocol for both outputs. A failed generation MUST leave the last known-good
HTML/assets active and MUST report the structured diagnostic.

When a browser receives a replacement generation, it MUST dispose the current
root and then perform the normal mount or strict hydration transaction. It
MUST NOT attach listeners or effects from the new generation before structural
validation succeeds. Generation IDs prevent an older asynchronous build or
browser event from replacing a newer one.

Development reload and hot replacement do not change the hydration guarantee:
the browser still adopts existing server nodes, never clones a second tree,
and never silently repairs a mismatched subtree.

For the v0.2.0 workflow, the public development supervisor owns the public
HTTP port and may proxy to a health-checked native SSR child on an internal
loopback port. After a successful SSR build it switches to the new child before
stopping the old one. The browser receives a full reload when the SSR output or
document shell changes; client-only changes may use root-scoped HMR.

---
# Document: MEMORY_LIFECYCLE_SPEC.md
# Memory and Component Lifecycle Specification

## 1. Ownership goal

Every effect, listener, dynamic range, and component instance has a clear owner and deterministic teardown. Avoid strong cycles, leaks, stale callbacks, and updates to detached DOM.

## 2. Scope tree

```text
RootScope
└── AppComponentScope
    ├── Effect
    ├── EventListener
    ├── ChildComponentScope
    │   ├── Effect
    │   └── EventListener
    └── DynamicRangeScope
        ├── ItemScope
        └── ItemScope
```

Parents own child scopes downward. Child resources must not strongly own parents; use weak parent references or explicit downward ownership.

## 3. Internal owner contract

An internal `OwnerScope` supports child creation, resource registration, idempotent disposal, disposed-state checks, and RAII installation as current owner. It owns effect/listener/range handles. If a resource is created outside an owner, it must be returned as an explicit handle or produce a clear ownership contract—never silently leak.

## 4. Creation and nesting

Component construction installs an owner guard. Nested component calls create child scopes and restore the parent owner on return. Effects/listeners created during construction register with the active scope. Native panics during construction unwind through the guard and dispose resources already registered to the incomplete scope. On `wasm32-unknown-unknown`, arbitrary Rust panics are fatal traps; recoverable construction failures must return `Result` and dispose the incomplete scope before returning.

## 5. Disposal order

1. Mark scope as disposing; reject new registrations.
2. Dispose child scopes depth-first.
3. Dispose event listeners.
4. Dispose effects and remove pending work.
5. Dispose dynamic-range resources.
6. Run remaining user cleanup callbacks.
7. Release DOM references and mark disposed.

This order is normative. Cleanup attempts remaining resources even if one
cleanup callback fails. Native cleanup panics are captured, the remaining
resources are released, and the first panic is returned as
`ScopeDisposeError::CleanupPanicked` after the cleanup pass.
Recoverable WASM cleanup failures are returned as `Result`/`JsValue`; arbitrary
WASM panic recovery is not promised. The browser `wasm32-unknown-unknown` build
uses `panic=abort`: a panic inside a cleanup traps before `catch_unwind`, so
the `CleanupPanicked` return value applies to unwinding builds only. Because
`solarix-dom` is compiled only for `wasm32`, the repository's `wasm-pack` tests
cannot exercise that path; they cover recoverable `Result`/`JsValue` cleanup
failures, and the `CleanupPanicked` construction remains covered by code
review rather than a runtime assertion.

## 6. DOM ownership

A component scope owns its root node/range. `DomNode::dispose()` explicitly disposes the associated root scope, and `DomNode::unmount()` disposes it before removing the exact root node from its parent. Parent unmount disposes descendants before removing the parent DOM. Child scope cannot outlive the range containing its nodes. Range callbacks retain only a weak owner reference, so the owner/effect/range graph has no strong cycle.

## 7. Forbidden leak patterns

No unconditional `Closure::forget`; no strong signal-to-effect cycle; no callback retained after dispose; no stale range handle after replacement; no listener after unmount; no pending queue entry that resurrects a disposed effect.

## 8. Tests

Nested teardown; repeated dispose; parent-before-child; disposal while queued/during flush; recoverable WASM construction/cleanup errors; list replacement; listener closure released; no post-unmount DOM mutation. A native cleanup-panic test requires a native-testable scope core (or an unwinding WASM test build); the current `panic=abort` browser build traps before `catch_unwind`, as documented in §5.

---
# Document: DEV_SERVER_SPEC.md
# Solarix v0.2.0 — Development Server and Build Workflow Specification

**Status:** normative contract for the `v0.2.0` development branch. The
v0.1.0 runtime contract remains the baseline. The release gates in §26 pass
in CI, so the features in this document are implemented.

## 1. Purpose

The v0.2.0 workflow makes a Solarix application usable locally with one
command while preserving the runtime architecture:

- `.rsx` is compiled into ordinary Rust;
- `rustc` remains responsible for Rust syntax, types, ownership, and borrows;
- the client uses the real browser DOM through WASM;
- SSR renders native HTML;
- there is no Virtual DOM, tree diff, or implicit component re-execution.

The workflow coordinates `.rsx` compilation, native SSR, WASM assets,
`wasm-bindgen`, an HTTP server, file watching, browser diagnostics, reload,
and root-scoped hot replacement. It is development tooling and is not a
production runtime guarantee.

## 2. Package architecture

Solarix keeps the five existing packages:

| Package | Responsibility |
|---|---|
| `solarix` | Runtime facade and target-aware re-exports |
| `solarix-reactivity` | Signals, effects, memos, scheduler, and disposal |
| `solarix-dom` | WASM DOM, hydration, events, scopes, and ranges |
| `solarix-ssr` | Native HTML, escaping, markers, and explicit state |
| `solarix-compiler` | Deterministic `.rsx` to `.rs` compiler and `solarix-c` |

Only one new package is added:

```text
solarix-cli
```

`solarix-cli` contains the CLI, scaffold generator, development supervisor,
watcher, HTTP server, WebSocket bridge, diagnostics overlay protocol, asset
pipeline, reload, and HMR. These are modules inside one host-only package;
there are no separate watcher, overlay, server, or protocol crates.

`solarix-compiler` remains focused on compilation. Development-server
dependencies must not be added to the runtime crates or transitively to the
`solarix` facade.

## 3. Consumer experience

The official first-use workflow is:

```bash
cargo install solarix-cli --version 0.2.0 --locked
solarix new my-app
cd my-app
cargo run
```

After the scaffold is created, the normal development command is only:

```bash
cargo run
```

For an existing application, the equivalent initialization command is:

```bash
solarix init
cargo run
```

The production build uses the same application:

```bash
solarix build
```

which writes the deployable output to `target/solarix/build/` in the mode
configured in `solarix.toml` (see section 17).

The scaffold is the supported way to make `cargo run` start the Solarix
development workflow. `cargo solarix dev` is not a required command or a
second canonical workflow in v0.2.0.

`cargo run` MUST start a host-side process, bind by default to
`127.0.0.1:3000`, print the URL, and remain running until explicitly stopped.
A failed bind MUST produce an actionable error and must not silently choose an
unknown port.

## 4. Default consumer layout

`solarix new` generates one Cargo package, not a three-crate workspace:

```text
my-app/
├── Cargo.toml
├── solarix.toml
├── index.html
├── public/
│   └── favicon.svg
└── src/
    ├── main.rs
    ├── lib.rs
    ├── app.rsx
    ├── client.rs
    ├── server.rs
    ├── bin/
    │   └── solarix-ssr.rs
    └── generated/
```

`index.html` lives at the project root and is a clean document shell: it
contains the root ID, content and script tokens but no development code. The
development server injects its overlay, state payload and bootstrap into
`<head>` when serving the page, and `solarix build` resolves the same file
for production. `public/` holds static assets only and is copied verbatim
into builds.

The generated `Cargo.toml` has a default host binary named `solarix-dev` and
uses the `solarix-cli` library. `src/main.rs` is the generated host runner;
the consumer does not implement the supervisor manually.

The generated host entrypoint calls the CLI library's stable runner entrypoint
with the application root and command-line arguments. The exact generated
shape is:

```rust
fn main() -> Result<(), solarix_cli::DevError> {
    solarix_cli::run_from_env()
}
```

The generated manifest sets `default-run = "solarix-dev"`, keeps the client
library target available for `wasm32-unknown-unknown`, and declares
`solarix-cli` only for the host runner. The scaffold owns these details so a
consumer does not manually wire a second server binary.

`app.rsx` is the shared UI source. `client.rs` and `server.rs` are target-aware
entry modules generated by the scaffold. `src/generated/` is build-owned and
must not be hand-edited. The existing `ui/server/client` workspace remains a
supported advanced layout, but it is not the default consumer experience.

## 5. Development configuration

The generated configuration is:

```toml
[app]
source = "src/app.rsx"
root = "app"
ssr = true

[dev]
host = "127.0.0.1"
port = 3000
open = false
reload = true
hmr = true
debounce_ms = 150

[build]
mode = "ssr"
```

Configuration decisions:

- `app.source` identifies the `.rsx` entrypoint and the root of the module tree discovered through top-level `mod name;` declarations (see `IMPLEMENTATION_CONTRACT_ADDENDUM.md` §5.1);
- `app.root` identifies the DOM element ID used by mount/hydration;
- `app.ssr = true` enables SSR and strict hydration;
- `app.ssr = false` enables client-only mounting;
- `build.mode` selects the production build mode (`ssr` or `static`);
- `dev.open = true` may open the browser automatically;
- `dev.port = 0` is not supported because the URL must be predictable;
- the default debounce is 150 milliseconds;
- unknown keys MUST produce a configuration diagnostic;
- configuration MUST NOT enable fragments, keyed reconciliation, implicit
  clones, or a different hydration protocol.

The generated runner accepts equivalent command-line overrides:

```bash
cargo run -- --port 8080
cargo run -- --host 127.0.0.1
cargo run -- --no-hmr
cargo run -- --open
```

`--host` requires an IP address, `--port` requires a valid port, and unknown
options fail. `solarix dev` and `solarix build` reject a missing or mismatched
`.solarix/scaffold-version` marker or legacy `include!("generated/app_client.rs")`
/ `include!("../generated/app_ssr.rs")` paths with `E-SCAFFOLD-STALE` pointing
to `MIGRATION_GUIDE_v0.2.0.md`.

## 6. Development process

`solarix-cli` is the public supervisor and has these responsibilities:

1. Read and validate `solarix.toml`.
2. Resolve the application package and source entrypoint.
3. Watch source and build inputs.
4. Assign a build generation.
5. Compile the client and SSR outputs from the same `.rsx` source.
6. Build the native SSR process.
7. Build the WASM client and run `wasm-bindgen`.
8. Publish a complete generation atomically.
9. Serve HTML, assets, and the development WebSocket.
10. Notify the browser of success or failure.
11. Reload or hot-replace the root.
12. Shut down child processes and sockets deterministically.

The public development server owns the public port. The generated native SSR
application runs as a child on an internal loopback port. After a successful
SSR rebuild, the supervisor starts the new child, performs a health check,
atomically switches the proxy to it, and then stops the old child. This avoids
public port conflicts and preserves the URL during rebuilds.

## 7. Build pipeline and generations

For every source generation the logical pipeline is:

```text
.rsx / Rust / Cargo inputs
        ↓
Solarix compiler: client + SSR Rust
        ↓
native SSR build + wasm32 client build
        ↓
wasm-bindgen browser bindings
        ↓
manifest and content hashes
        ↓
atomic generation publication
        ↓
reload or root HMR
```

The same `.rsx` source, compiler version, marker protocol, and compiler
options MUST be used for client and SSR. The supervisor may call the compiler
library or `solarix-c`, but both paths MUST produce equivalent output.

Generated artifacts are stored under:

```text
target/solarix/dev/generations/<generation>/
```

Each complete generation contains:

```text
app.js
app_bg.wasm
manifest.json
diagnostics.json
```

`diagnostics.json` is a JSON object with `protocol` (`solarix-dev/v1`),
`generation`, a `diagnostics` array (empty for a successful generation), and
`source_maps` with one versioned source-map entry per compiled `.rsx` unit
(filled from the compiler artifact). Failed builds report diagnostics through
the terminal and `build_failed` event without publishing a generation.

The supervisor writes to a temporary generation, validates all stages, and
renames it into the active generation only after success. A failed stage MUST
NOT publish partial files or overwrite user-authored source.

Each successful generation has a monotonically increasing ID and content
hashes. A stale build can finish, but it MUST NOT publish after a newer
generation has been accepted.

## 8. WASM and `wasm-bindgen`

The CLI uses `wasm-bindgen-cli-support` internally so the consumer does not
need to install a separate `wasm-bindgen` executable. Its version MUST match
the `wasm-bindgen` version used by the generated client.

The CLI checks for the `wasm32-unknown-unknown` Rust target. If it is absent,
the command fails with the exact `rustup target add wasm32-unknown-unknown`
instruction; it does not silently mutate the user's Rust toolchain.

The generated browser module is loaded by the development bootstrap and is
never paired with a WASM binary from another generation.

## 9. HTTP routes and HTML

The public development server serves:

```text
GET /
GET /__solarix/assets/<generation>/app.js
GET /__solarix/assets/<generation>/app_bg.wasm
GET /__solarix/manifest.json
GET /__solarix/ws
```

The initial SSR document has this shape:

```html
<!doctype html>
<html>
<head>
    <meta charset="utf-8">
    <title>Solarix App</title>
</head>
<body>
    <div id="app"><!-- SSR output and Solarix markers --></div>
    <script type="module" src="/__solarix/assets/12/app.js"></script>
</body>
</html>
```

The exact application HTML may customize the document shell, but the root ID,
state payload, markers, and active generation asset URLs MUST be explicit.
The shell file on disk stays free of development code: the server renders `/`
by injecting the development block (overlay styles, development state payload
and bootstrap) into the shell's `<head>` before resolving the generation
tokens. Production resolves the same file without injection (section 17).

The server MUST NOT serve `.rsx`, `.rs`, `Cargo.toml`, `Cargo.lock`, or
arbitrary files from `target`. Static files are served only from `public/` and
the active build generation.

### SPA fallback for client-side routing

When the application uses the client-side router (`ROUTER_SPEC.md`), direct
URL loads and browser refreshes on non-root paths (for example `/about` or
`/post/42`) must reach the client router, not a 404. The development server
therefore serves the active generation's `index.html` shell for any GET path
that is not:

- `/__solarix/*` (manifest, assets, WebSocket);
- an existing file under `public/`;
- `/` or `/index.html` (the shell itself).

The shell contains the router bootstrap, which reads `window.location.pathname`
and renders the matching route. Production serving (`solarix build`, mode
`"ssr"`) performs route matching on the server and renders only the matched
route; the static export (`mode = "static"`) relies on client-side routing
after the prerendered initial route hydrates.

## 10. Client bootstrap and root lifecycle

The generated client entry exposes these `wasm-bindgen` operations:

```rust
#[wasm_bindgen]
pub fn mount(root_id: &str) -> Result<(), JsValue>;

#[wasm_bindgen]
pub fn hydrate(root_id: &str) -> Result<(), JsValue>;

#[wasm_bindgen]
pub fn dispose() -> Result<(), JsValue>;
```

The generated JavaScript bootstrap calls `hydrate` when SSR is enabled and
`mount` otherwise. `dispose` releases the active root scope, effects,
listeners, ranges, callbacks, and DOM references.

The runtime may expose a public root handle in `solarix-dom`; this does not
create another package. New effects or listeners MUST NOT be attached before
normal mount or strict hydration validation succeeds.

Hydration still adopts existing DOM objects and never creates a second tree.

## 11. File watcher

The watcher observes:

- `.rsx` files;
- Rust source;
- `Cargo.toml` and `Cargo.lock`;
- `build.rs`;
- `solarix.toml`;
- `public/` files.

It also observes `.css` files referenced by `css!` and `.rsx` modules
discovered from `app.source`; changing a `.css` file triggers a client-only
rebuild and root HMR that updates `<style data-solarix-css="key">` elements via
`inject_styles` without a full reload (see `DOM_RUNTIME_SPEC.md` §11).

It ignores:

- `.git`;
- `target/`;
- `target/solarix/`;
- generated files;
- editor temporary files.

The watcher MUST:

- perform an initial build before serving;
- debounce a burst of filesystem events;
- group duplicate events;
- handle create, modify, rename, and delete events;
- run at most one build at a time;
- mark a newer build as pending while an older build is active;
- compile only the newest pending state after the active build finishes;
- prevent stale generations from being published;
- report changed paths and generation IDs;
- close watchers, sockets, and child processes on normal termination.

## 12. Build states and failure behavior

The supervisor states are:

```text
NoBuild
Building
Active(generation)
Failed(active_generation)
Replacing(generation)
```

Rules:

- if the first build fails, the server shows only the development error page;
- if an active build fails, the previous application remains interactive;
- a failed HMR attempt falls back to full page reload;
- a failed full reload leaves the previous active generation available;
- no failed generation may activate a partial root;
- the phrase “when possible” is not used as a behavior requirement.

## 13. Versioned WebSocket protocol

All WebSocket messages are JSON with this envelope:

```json
{
  "protocol": "solarix-dev/v1",
  "type": "build_succeeded",
  "generation": 12,
  "payload": {}
}
```

Required message types:

```json
{
  "protocol": "solarix-dev/v1",
  "type": "hello",
  "generation": 12,
  "payload": { "hmr": true }
}
```

```json
{
  "protocol": "solarix-dev/v1",
  "type": "build_started",
  "generation": 13,
  "payload": {}
}
```

```json
{
  "protocol": "solarix-dev/v1",
  "type": "build_succeeded",
  "generation": 13,
  "payload": {
    "client_changed": true,
    "ssr_changed": false,
    "assets": {
      "js": "/__solarix/assets/13/app.js",
      "wasm": "/__solarix/assets/13/app_bg.wasm"
    }
  }
}
```

```json
{
  "protocol": "solarix-dev/v1",
  "type": "build_failed",
  "generation": 14,
  "payload": {
    "active_generation": 13,
    "diagnostics": []
  }
}
```

```json
{
  "protocol": "solarix-dev/v1",
  "type": "reload",
  "generation": 15,
  "payload": { "reason": "ssr_changed" }
}
```

```json
{
  "protocol": "solarix-dev/v1",
  "type": "hmr",
  "generation": 16,
  "payload": {
    "js": "/__solarix/assets/16/app.js",
    "wasm": "/__solarix/assets/16/app_bg.wasm"
  }
}
```

On connection and reconnection, the browser receives the current generation
before processing new events. Events with a generation older than the active
generation are ignored.

## 14. Diagnostics and browser overlay

Every compiler, Cargo, linker, `wasm-bindgen`, server, watcher, and
configuration error is normalized as:

```json
{
  "phase": "compiler",
  "code": "E-MISMATCHED-TAG",
  "message": "closing tag does not match opening tag",
  "file": "src/app.rsx",
  "line": 8,
  "column": 5,
  "end_line": 8,
  "end_column": 12,
  "source": "</section>",
  "generation": 14
}
```

The compiler adds a source map from generated Rust spans to original `.rsx`
spans. Each generation publishes these maps in `diagnostics.json` under
`source_maps` (per compiled `.rsx` unit, keyed by `source_file`), alongside the
normalized diagnostics list and protocol/generation envelope. Rust errors are
parsed using a machine-readable diagnostic format and remapped when the
generated span has a source entry. Unmapped errors retain the generated file
and location and are explicitly labeled as generated-code diagnostics.

The browser overlay:

- exists only in development;
- renders diagnostic strings as text, never untrusted HTML;
- displays phase, code, file, line, column, source, and message;
- allows copying the diagnostic;
- is removed after a successful build;
- is not injected into production SSR HTML.

On the first failed build the error page is displayed. After an active
generation exists, a failed build keeps that application interactive while
showing the overlay.

## 15. Reload and hot replacement

The v0.2.0 hot replacement contract is root-scoped:

```text
active root
    ↓ dispose
old resources released
    ↓ load and validate new JS/WASM generation
new root mounted or hydrated
    ↓
new root active
```

The replacement MUST dispose the old root before activating the new root. It
must release effects, listeners, ranges, callbacks, owner scopes, and DOM
references. A failed replacement MUST NOT leave a partially active new tree.

The old WASM instance, generated JavaScript closures, listeners, effects, and
root references MUST no longer execute after disposal. The browser may retain
an internal compiled `WebAssembly.Module`; module memory reclamation is not a
Solarix-observable guarantee.

The v0.2.0 HMR mode does not preserve:

- component identity;
- keyed list identity;
- signals or memos;
- props;
- `Children` payloads;
- arbitrary application state.

There is no automatic state serialization or private-runtime introspection in
v0.2.0. Client-only changes use root HMR. SSR or HTML-shell changes use full
page reload after the new SSR child is healthy. A failed HMR falls back to
full reload.

## 16. Security and production boundaries

Development mode binds to loopback by default. Remote binding requires an
explicit `allow_remote = true`, prints a warning, validates the request
origin, and requires a per-process random WebSocket token published in the
generation manifest consumed by the generated HTML bootstrap. For ordinary
HTTP requests in remote mode, a present `Origin` header must match `Host` and
`Host` is required; WebSocket upgrades require both `Origin` and `Host` to
match.

The watcher, WebSocket, overlay, reload, HMR, source diagnostics, and local
paths are development-only. Production builds exclude them through the
host-only CLI boundary and must not expose compiler source paths or internal
diagnostics.

## 17. Production build (`solarix build`)

`solarix build` produces the deployable application from the same source as
the development workflow. The mode comes from `solarix.toml`:

```toml
[build]
mode = "ssr" # or "static"
```

`mode = "ssr"` is the default and requires `[app] ssr = true`;
`mode = "static"` renders the document at build time and ships no server
binary. An unknown mode fails with an actionable configuration error.

The command compiles the `.rsx` source through the shared compiler into
`src/generated/`, builds the native SSR binary and the
`wasm32-unknown-unknown` library in release mode, runs `wasm-bindgen`, and
writes the output to `target/solarix/build/`:

```text
target/solarix/build/
├── index.html
├── assets/
│   ├── entry.js
│   ├── app.js
│   ├── app_bg.wasm
│   └── snippets/       # wasm-bindgen inline JS snippets
├── favicon.svg         # files copied from public/
└── solarix-ssr         # only when mode = "ssr"
```

The output MUST NOT contain development material: no development bootstrap,
WebSocket client, overlay, reload/HMR code, the development lowercase
`__solarix-state` payload, or `solarix-dev/v1` protocol strings. The compiled
client may reference the production SSR hydration state script id
`__SOLARIX_STATE__` so `hydrate` validates explicitly registered state when
present. The on-disk `index.html` is the same clean
shell the development server uses; development tokens that exist only in the
injected development block cause an explicit `E-BUILD-DEV-TOKEN` build error.

Shell token resolution:

- `__SOLARIX_ROOT_ID__` resolves to `[app] root`;
- `__SOLARIX_JS_URL__` resolves to `/assets/entry.js`;
- `__SOLARIX_WASM_URL__` resolves to `/assets/app_bg.wasm`;
- `__SOLARIX_SSR_CONTENT__` stays in place when `mode = "ssr"` (the
  production binary replaces it per request) and is replaced with the
  prerendered document when `mode = "static"`;
- any other unresolved `__SOLARIX_*` token fails the build with an actionable
  diagnostic naming the token.

`assets/entry.js` is generated: it initializes the `wasm-bindgen` glue with
`/assets/app_bg.wasm` and then calls `hydrate` (SSR mode, and for
`[app] ssr = true` client attach) or `mount` (client-only applications) on
`[app] root`.

When `mode = "static"` and `[app] ssr = true`, the production SSR binary is
executed once with `SOLARIX_SSR_RENDER=1` to prerender the document; the
binary itself is not shipped. A prerender failure fails the build and writes
no output.

### Production serving (`mode = "ssr"`)

The shipped `solarix-ssr` binary serves HTTP directly:

- port: `SOLARIX_SSR_PORT`, then `PORT`, then `3000`;
- binds all interfaces (`0.0.0.0`);
- accepts `GET` requests only and answers other methods with
  `405 Method Not Allowed`;
- serves the resolved shell at `/` and `/index.html`, files from the build
  directory with correct MIME types, and `{"status":"ok"}` at
  `/__solarix/health`;
- MUST NOT serve itself, `.rs`/`.rsx` files, `Cargo.toml`, `Cargo.lock`, or
  any path that escapes the build directory;
- the development shutdown route only exists when the development supervisor
  supplies a non-empty shutdown token; an empty token never authorizes a
  shutdown request.

When the development supervisor starts the child instead (shell path and
port supplied through `SOLARIX_SSR_SHELL`/`SOLARIX_SSR_PORT`), the previous
development behavior is unchanged: loopback binding, manifest health payload,
and supervisor-driven shell replacement.

## 18. Dependencies and versions

The development-only dependencies are confined to `solarix-cli`. Its current
dependencies are `serde`, `serde_json`, `toml`, `wasm-bindgen-cli-support`, and
`solarix-compiler`; `libc` is used on Unix for signal handlers. The server and
watcher use the standard library (`TcpListener`, threads, and polling), not
Tokio, Axum, or `notify`. Each dependency MUST be checked for license,
maintenance, Rust 2024 compatibility, native/WASM impact, and size before
addition.

The coordinated release is:

```text
solarix              0.2.0
solarix-reactivity   0.2.0
solarix-dom          0.2.0
solarix-ssr          0.2.0
solarix-compiler     0.2.0
solarix-cli          0.2.0
```

Every gate must pass before publication. Synchronized versions prevent the
compiler from generating code incompatible with the runtime.

## 19. Required v0.2.0 tests

### CLI and configuration

- `solarix new` creates a one-package application;
- `solarix init` initializes an existing application;
- generated `cargo run` starts the server;
- invalid configuration keys and values fail clearly;
- CLI argument overrides (`--host`, `--port`, `--open`, `--no-hmr`) work;
- `E-SCAFFOLD-STALE` rejects stale version markers and legacy include paths in
  `solarix dev` and `solarix build`;
- watcher debounce, duplicate events, create/modify/rename/delete, ignored
  paths, and clean shutdown work.

### Build and assets

- one `.rsx` source produces client and SSR outputs;
- native SSR and WASM builds pass;
- `wasm-bindgen` assets are generated without manual installation;
- manifests contain generation, compiler, asset URLs, and hashes;
- failed stages publish no partial generation;
- stale builds cannot replace newer generations.

### Production build (`solarix build`)

- `solarix build` writes `target/solarix/build/` with the resolved shell,
  assets, entry module, and `public/` files;
- the output contains no development material (bootstrap, WebSocket, overlay,
  reload/HMR, development state payload, `solarix-dev/v1` strings);
- development tokens in `index.html` fail with an actionable diagnostic;
- `mode = "ssr"` ships the production binary and keeps
  `__SOLARIX_SSR_CONTENT__` for per-request replacement;
-   `mode = "static"` prerenders the document and ships no binary;
- the production binary serves the shell and assets with correct MIME types,
  answers non-GET methods with 405, and rejects traversal, source files, Cargo
  manifests, and itself;
- a real browser hydrates the prerendered static document: the client
  generation is attached and the SSR markers remain in the adopted root.

### Server and protocol

- `/` serves SSR or the client-only shell;
- JavaScript and WASM assets are served only from active generations;
- private source and Cargo files are not served;
- the SSR child is health-checked and swapped safely;
- WebSocket handshake, reconnect, generation ordering, and protocol errors
  are tested;
- loopback binding, origin checks, and token validation are tested.

### Diagnostics and browser behavior

- compiler, Rust, linker, `wasm-bindgen`, server, watcher, and configuration
  errors reach the terminal and overlay;
- generated Rust errors remap to `.rsx` when possible;
- overlay text is escaped safely;
- successful builds remove the overlay;
- active applications remain usable after a failed rebuild.

### Reload and HMR

- full reload works;
- client-only changes perform root HMR;
- SSR changes perform full reload after the new SSR child is healthy;
- old root resources are disposed;
- old listeners and effects cannot run;
- a failed HMR falls back to full reload;
- an old generation event is ignored;
- no partial new root becomes active.

The CI browser gate must exercise the actual scaffold, execute `cargo run`,
open the local URL, change an `.rsx` file, observe HMR, introduce a syntax
error, verify the overlay, fix the source, and verify recovery.

## 20. Explicit v0.2.0 boundaries

The v0.2.0 workflow does not add:

- Virtual DOM or tree diffing;
- fragments or multiple component roots;
- keyed reconciliation;
- automatic state preservation during HMR;
- module-level WASM hot swapping;
- production HMR;
- implicit signal or prop serialization;
- arbitrary markup acceptance;
- a second canonical development command besides scaffolded `cargo run`.

## 21. Configuration and scaffold semantics

Configuration precedence is: built-in defaults, `solarix.toml`, then explicit
CLI flags. Environment variables are not part of the public configuration
contract. `solarix new DIR` requires a missing or empty directory and never
overwrites it. `solarix init` is idempotent in the current directory and never
overwrites an existing file; conflicting files produce an actionable error.
Neither command mutates a Rust toolchain or installs a target.

The generated package contains one host binary named `solarix-dev`, one native
SSR binary named `solarix-ssr`, and a `cdylib`/`rlib` library target for the
WASM client. `src/generated/` is build-owned. The generated app source has
target-gated client/SSR return types (a target-gated `DomNode` type alias),
so one `.rsx` source and one markup template are compiled twice without
making `DomNode` available to native code and without diverging slot IDs
between client and SSR.

## 22. Generation manifest schema

`manifest.json` has this versioned shape:

```json
{
  "protocol": "solarix-dev/v1",
  "generation": 12,
  "compiler_version": "0.2.0",
  "marker_protocol": "solarix:v1",
  "websocket_token": "...",
  "client_changed": true,
  "ssr_changed": false,
  "assets": {
    "js": { "url": "/__solarix/assets/12/app.js", "sha256": "...", "bytes": 123 },
    "wasm": { "url": "/__solarix/assets/12/app_bg.wasm", "sha256": "...", "bytes": 456 }
  }
}
```

Hashes are SHA-256 of the published bytes. A generation is publishable only
when every referenced asset exists and its hash matches. The active generation
pointer is changed only after the manifest, assets, SSR output and child health
check succeed. Builds use a process-local monotonically increasing ID; an old
build cannot publish after a newer build has been accepted. At least the active
and immediately previous generation are retained.

## 23. SSR child and HTTP behavior

The native SSR child exposes `GET /__solarix/health` on an internal loopback
port and returns JSON containing the generation and `solarix-dev/v1`. The
supervisor requires health readiness within a 5-second budget and retries the
probe for up to 30 attempts; each probe has a 250 ms timeout. It terminates
the old child only after the new child is healthy; graceful termination has a
2-second deadline before forced termination. Regular SSR page responses use a
5-second read timeout.

The public server accepts GET and WebSocket upgrade requests only. Unknown
paths return `404`, except route-like paths, which fall back to the active
ssr document as described in section 9; while the first build is running, `/`
returns `503`. Asset responses use immutable generation URLs,
`application/javascript` or `application/wasm`, and `Cache-Control: no-store`
in development. Source files, Cargo files, lockfiles and paths escaping
`public/` or the active generation are never served. The public supervisor owns
the configured port; port `0` is invalid.

## 24. WebSocket schema and ordering

Every message contains `protocol`, `type`, `generation` and `payload`. The
server sends `hello`, `build_started`, `build_succeeded`, `build_failed`,
`diagnostic`, `reload` and `hmr`. A client rejects an unknown protocol, ignores
messages older than its active generation, and processes equal-generation
messages in arrival order. On reconnect the server sends `hello` followed by
the current generation state before future events. Invalid JSON, missing
fields and oversized messages close the connection with a protocol error.

The WebSocket token is per-process, published in the manifest, sent in the
`hello` payload, and compared
before any build event is accepted. Remote binding requires
`allow_remote = true`, a matching `Origin` and `Host`, and the token. Loopback
mode still validates the token. The token is never printed to the terminal.

## 25. HMR classification and failure transaction

Changes affecting SSR output, the document shell, `app.ssr`, root ID or the
marker protocol always produce a full reload. A change affecting only client
artifacts may produce root HMR when `hmr=true`; otherwise it produces a full
reload. A `.css` change is client-only: the new generation is built, root HMR
runs `inject_styles`, and the page is not reloaded. If classification is
uncertain, full reload is selected.

HMR executes `dispose`, `unmount`, load, construct and then activate. No old
effect, listener, callback, range, root handle or active WASM instance may run
after `dispose`. If the new module fails to load or construct, the browser
performs a full reload against the last successful generation. A failed build
never changes the active generation.

## 26. Reproducible v0.2.0 gate

The end-to-end gate runs in a temporary directory with a fixed timeout, a
readiness request, a browser that supports WebAssembly and WebSocket, and a
guaranteed process cleanup trap. It creates a scaffold, runs `cargo run`,
opens `/`, edits `.rsx`, observes a generation-ordered HMR/reload event,
introduces a syntax error, verifies the terminal and overlay diagnostic, fixes
the source, and verifies recovery. The test records the exact toolchain and
browser versions and fails if any child process remains.

The repository gates are:

- `scripts/verify-v020-e2e.sh` for the host, HTTP, failure-preservation,
  multi-file `mod`/`css!` style-in-head generation, `.css` hot update, and
  WebSocket flow;
- `scripts/verify-v020-browser-e2e.sh` for Chrome mount and root HMR;
- `scripts/verify-v020-production.sh` for production WASM dependencies and
  production exclusion;
- `scripts/verify-v020-release.sh` for package/install and the
  `cargo publish --dry-run` publication rehearsal;
- `scripts/verify-v020-build.sh` for `solarix build` output structure,
  production binary serving, and browser hydration of the static export;
- `scripts/verify-v020-router.sh` for route matching, `use_params()`,
  `use_query()`, `<Link>` navigation with `pushState`, `popstate`, scroll
  restoration, client guards, page replacement disposal, SSR route rendering,
  hydration parity, and development server SPA fallback.

## 27. Mandatory completion gates

These are release requirements and MUST be backed by reproducible automated
tests in the repository:

1. Scaffold E2E covers `cargo run`, SSR, WASM assets, manifest publication,
   failed-build preservation, debounce, WebSocket reconnect/order, reload and
   root HMR.
2. Compiler artifacts contain AST/expression-level source-map entries. Cargo
   JSON diagnostics are remapped to `.rsx` spans when possible and otherwise
   explicitly marked as generated diagnostics.
3. WebSocket frames and JSON envelopes enforce size, protocol, token,
   generation and message-type validation; invalid input closes with a
   protocol error.
4. Browser E2E proves HMR disposal of the old root, effects, listeners,
   ranges, callbacks and handles before new-root activation, including HMR
   failure fallback to full reload.
5. Watcher tests cover debounce, one active build, newest pending build, stale
   publication suppression and clean shutdown.
6. HTTP tests cover root, `public/`, active assets, binary bodies, MIME types,
   404s and traversal/source-file rejection.
7. `solarix.toml` uses complete TOML parsing with unknown-field, type, span and
   semantic validation tests.
8. A release test packages all six packages, rehearses publication with
   `cargo publish --dry-run` for every package whose workspace dependencies
   exist on crates.io (all six after the dependency versions are published),
   and installs `solarix-cli` locally to scaffold a consumer application.
9. Workspace manifests pass format, Clippy with `-D warnings`, and tests
   without redundant metadata warnings.
10. The production build gate proves `solarix build` output structure, the
   absence of development material, production binary serving, and real
   browser hydration of the prerendered static export.
11. The router gate proves route matching (`/`, `/about`, `/post/:id`, `*`),
   parameter capture via `use_params()`, query string via `use_query()`,
   `<Link>` navigation with `pushState`, `popstate` back/forward, scroll
   restoration, client guards, page replacement disposal, SSR route rendering,
   hydration parity, and development server SPA fallback.

The v0.2.0 release MUST NOT be declared complete when a gate is only manually
observed or documented without an automated assertion.

---
# Document: ROUTER_SPEC.md
# Solarix v0.2.0 — Client-Side Router Specification

**Status:** normative design for the v0.2.0 client-side router (approved approach A:
native `.rsx` components, no separate crate, no file-based routing).

## 1. Intent

Let Solarix applications render full page components per route (`/`, `/about`,
`/post/:id`) without reloading the browser, capture route parameters (`:param`),
read query strings (`?a=1&b=2`), and navigate via `<Link>` or programmatic
`navigate()`. The router lives inside the existing v0.2.0 runtime: components
run once per instance, effects update exact DOM targets, dynamic ranges swap
page content, and disposal is deterministic. There is no Virtual DOM, no
keyed reconciliation, and no state preservation between routes.

## 2. Goals

- Declare routes natively in `.rsx` with `<Router>` and `<Route path="/">`.
- Capture route path parameters (`/post/:id` → `use_params()` returns `{"id": "..."}`).
- Read the query string (`use_query()`).
- Navigate without full-page reload (`<Link href="/about">`, `navigate("/about")`).
- React to browser back/forward via `popstate`.
- SSR renders the route matching the request URL; the client hydrates and takes over.
- Page replacement disposes the old page scope and mounts the new one; no page
  state survives a route change (consistent with v0.2.0 HMR semantics).
- Development server falls back any non-asset, non-`__solarix` path to the
  `index.html` shell so direct URL loads work in client-side routing.
- Optional per-route scroll restoration (`scroll={true}`, opt-in, off by default).
- Optional per-route navigation guard (`guard` fn) with optional redirect target.

## 3. Non-goals

- Transition animations between routes (the user can implement these with CSS).
- Preserving signals, props, or DOM state when switching routes.
- Lazy-loading / code-splitting of page modules.
- Scroll restoration on by default (must be opted in per route).
- Nested routes / route trees beyond one level of `<Route>` inside `<Router>`.
- A `rsx!` macro or `for:`/`if:` directives.
- Server-side prerendering of every route at build time (only the requested
  route is rendered per SSR request).

## 4. Constraints (v0.1.0 invariants preserved)

1. `.rsx` is transformed into `.rs`; `rustc` remains the compiler. No new
   macro syntax; `<Router>`, `<Route>`, `<Link>` are ordinary custom
   components (uppercase names resolve to Rust types).
2. Components execute once per instance; signal updates do not re-run the
   component function.
3. No Virtual DOM, no tree diffing, no keyed reconciliation.
4. Each dynamic range has stable start/end anchors; page swaps use whole-range
   replacement between those anchors.
5. Effects, listeners, ranges, and child components belong to an owner scope
   with deterministic disposal.
6. Single-threaded `Rc`/`Weak`/`RefCell` reactivity; no `Send`/`Sync` promise.
7. SSR and client share the AST, slot manifest, traversal order, and marker
   semantics.
8. Hydration is strict: validate structure before activating effects/listeners.

## 5. Public syntax

### 5.1 Router and routes

```rust
<Router>
    <Route path="/" page={Home} />
    <Route path="/about" page={About} />
    <Route path="/post/:id" page={Post} />
    <Route path="/post/:id/comments/:cid" page={PostComments} />
    <Route path="*" page={NotFound} />
</Router>
```

- `<Router>` is the root routing component. Exactly one per application root.
- `<Route path="/post/:id" page={Post} />` declares a route. `path` is a static
  string literal known at compile time. `page` is a component function
  (`fn() -> DomNode` on the client, `fn() -> String`/`TrustedHtml` on SSR).
  The user defines `RouteProps` in their own code; the compiler generates an
  ordinary struct literal call, so Rust name resolution applies.
- `path="*"` matches any route not matched by an earlier `<Route>` (fallback /
  404).
- Only static string literals are accepted for `path`; dynamic path expressions
  are rejected by the compiler (`E-ROUTE-PATH-NOT-STATIC`).
- Duplicate `path` values are a compile error (`E-ROUTE-DUPLICATE-PATH`).
- `*` may only appear as the last `<Route>` child (`E-ROUTE-STAR-NOT-LAST`).

#### Optional per-route scroll restoration

```rust
<Route path="/about" page={About} scroll={true} />
```

- `scroll` defaults to `false` (no scroll saving or restoration).
- When `scroll={true}`, the router saves `window.scrollY` when leaving the
  route and restores it when entering the same route again (including browser
  back/forward via `popstate`). Restoration happens after the new page is
  mounted.
- Scroll is client-only; SSR and hydration are unaffected.

#### Optional per-route navigation guard

```rust
<Route path="/dashboard" page={Dashboard} guard={require_auth} />
<Route path="/login" page={Login} />
```

- `guard` is an ordinary Rust function with signature
  `fn() -> Option<&'static str>`.
- `None` = allow navigation to the route normally.
- `Some("/login")` = cancel navigation to the guarded route and call
  `navigate("/login")` instead (redirect to another declared route).
- The guard is evaluated **once, synchronously, before mounting** the page of
  the target route. It reads current signal values with `.get()` at that
  instant.
- The guard cannot contain `.rsx`/JSX; components are mounted, not evaluated
  as booleans. Redirect targets should be other declared `<Route>` paths; the
  runtime re-matches the target, and an undeclared target matches no route and
  leaves the range empty.

### 5.2 Hooks: function not reactive vs signal inside an effect

```rust
let params = use_params(); // e.g. {"id": "42"} for /post/42
let query = use_query();   // e.g. {"a": "1", "b": "2"} for /?a=1&b=2
navigate("/about");        // programmatic navigation
```

- `use_params()` returns a `std::collections::BTreeMap<String, String>` of
  captured path parameters for the currently matched route. Empty when no
  parameters exist.
- `use_query()` returns a `BTreeMap<String, String>` parsed from the current
  query string. Empty when there is no query string.
- `navigate(path)` calls `history.pushState`, updates the router's current path,
  and triggers a page swap. It must be called inside an effect or event handler
  (tracked context); calling it during component construction is allowed
  (schedules the navigation after mount).
- All three are client-only (WASM). Calling them in native SSR code is a
  compile-time type error (they are gated behind `#[cfg(target_arch =
  "wasm32")]`).

#### Function not reactive vs signal inside an effect (guard context)

A guard is a plain function `fn() -> Option<&'static str>`. It reads signals
with `.get()` at navigation time.

| | Plain Rust function (non-reactive) | Signal read inside an effect |
|---|---|---|
| **When it runs** | Once, synchronously, before mounting the target route. | Re-runs whenever the observed signal changes. |
| **Reactivity** | Reads current signal values at navigation instant. Not re-evaluated if the signal changes later without a new navigation. | Can re-validate continuously as the signal changes. |
| **Fit for v0.2.0** | Fits the "component runs once" model. Simple, no extra lifecycle. | Requires an active effect observing the signal, plus disposal of that effect when leaving the route. Adds lifecycle complexity. |
| **Risk** | May read a stale value if the signal changed but no new navigation was attempted. | Can trigger unwanted navigation if the signal changes while the user is on a page. |

**Recommendation:** use the plain Rust function. It reads the signal at the
moment of navigation (e.g. `auth.logged_in.get()`), which is sufficient for the
common case ("is the user logged in now?"). A signal inside an effect adds a
lifecycle the v0.2.0 router does not yet manage simply.

### 5.3 Links

```rust
<Link href="/about">About</Link>
<Link href="/post/42">Post 42</Link>
```

- `<Link href="/about">` renders an `<a>` element whose click is intercepted:
  `prevent_default()`, `pushState`, then the router navigates to the new path.
- `href` must be a static string literal (`E-LINK-HREF-NOT-STATIC`).
- Right-click, middle-click, and `Ctrl/Cmd`+click are not intercepted (browser
  default opens a new tab/window).
- Non-`<Link>` anchors (`<a href="...">` without the `Link` component) are
  ordinary links and are not intercepted.

## 6. Routing semantics

### 6.1 Route matching

Routes are matched in declaration order against `window.location.pathname`
(client) or the request path (SSR).

- Static segments must match exactly (`/about` matches only `/about`).
- Parameter segments (`:id`) capture one path segment each (no `/` inside the
  value). `/post/:id` matches `/post/42` and captures `id = "42"`; it does not
  match `/post/42/comments`.
- `*` matches any remaining path as a fallback. It must be the last route.
- Trailing slashes are significant: `/about` and `/about/` are different paths.

### 6.2 Page replacement

When the current path changes:

1. The router evaluates the new path against the declared routes in order.
2. If a route matches and its guard (if any) returns `None`, its `page`
   component is rendered into a dynamic range with stable start/end anchors
   (same mechanism as `DYNAMIC_RANGES_AND_LISTS §3`).
3. If the guard returns `Some(path)`, navigation to that route is cancelled and
   `navigate(path)` is invoked instead.
4. The previous page's scope is disposed (effects, listeners, child components,
   ranges) before the new page is mounted.
5. If no route matches and there is no `*` route, the range is left empty.
6. Page state (signals, DOM nodes, component instances) does not survive a
   route change; each page mounts fresh. Users who need persistence must store
   it themselves (e.g. `localStorage` or an external signal) and restore it on
   mount.

### 6.3 Scroll restoration

- By default (`scroll={false}` or omitted), the router does not save or
  restore scroll position.
- With `scroll={true}`, on leaving a route the router records
  `window.scrollY` keyed by the current `pathname`. On entering that route
  again (including `popstate`/browser back), after the new page is mounted,
  the router calls `window.scrollTo(0, saved_y)`.
- Scroll restoration is client-only. SSR and hydration do not participate.

### 6.4 History integration

- The router calls `history.replaceState` on initial mount so the URL matches
  the current path without a new history entry.
- `<Link>` clicks call `history.pushState(path)` then navigate.
- `navigate(path)` calls `history.pushState(path)` then navigate.
- `popstate` events (browser back/forward) trigger a navigation to
  `window.location.pathname`.
- The router reads `window.location.search` for the query string on every
  navigation.

### 6.5 Nested routes — not supported; use composed paths

True nested routes (`<Route>` inside `<Route>`) are not part of v0.2.0. To
express hierarchy, declare a full composed path as a single top-level route
and let the page component decide what to render based on `use_params()`:

```rust
<Router>
    <Route path="/post/:id/comments/:cid" page={PostComments} />
    <Route path="/post/:id" page={Post} />
</Router>
```

Inside `PostComments`, `use_params()` returns both `id` and `cid`. No nested
scopes, no nested ranges, no extra disposal ordering.

## 7. SSR and hydration

### 7.1 Server-side rendering

On the server, the router receives the request path and renders only the
matching route's page. The SSR entry point changes from

```rust
fn main() {
    if let Err(error) = App::server::serve(App()) { ... }
}
```

to a path-aware renderer:

```rust
fn main() {
    // The SSR binary is given the request path (e.g. by the production server
    // or by `solarix build`'s static prerenderer) and renders that route.
    if let Err(error) = App::server::serve_route("/post/42") { ... }
}
```

`serve_route(path)` renders the Router with that path, which matches the route
and emits only the matched page's HTML between the route range markers.

### 7.2 Hydration

The client hydrates the same HTML the server produced. The Router reads
`window.location.pathname`, finds the matching route, and hydrates the page
component inside the existing range. Hydration validates marker identity and
order before activating effects, per `SSR_HYDRATION_SPEC.md`.

The current path is not part of the hydration state payload (it comes from
`window.location` on the client and from the request path on the server), so no
additional registration is required.

## 8. Code generation

The compiler recognizes the reserved native component names and lowers them
directly to the router runtime (see §11 for the resolved decision):

- `<Router>` emits a dynamic range with stable `rsN`/`reN` anchors and builds
the runtime route table; `<Route>` children are validated statically and are
not mounted as ordinary components. Each runtime route carries
`path: &'static str`, `page: fn() -> View`, `scroll: bool`, and
`guard: Option<fn() -> Option<&'static str>>`.
  (`View = DomNode` on client, `View = String`/`TrustedHtml` on SSR.)
- `<Link href="/about">` lowers to `<a href="/about">` plus a direct click
listener that performs client navigation. Its children are rendered inside the
anchor normally.
- `use_params()`, `use_query()`, `navigate()` are ordinary function calls
  compiled as-is; their definitions live in the router module (`solarix::router`
  on the client, absent on native).
- User declarations named `RouteProps`/`LinkProps` or stub functions named
  `Router`/`Route`/`Link` are not called by generated code.

The compiler validates:
- `path` and `href` are static string literals (not expressions).
- `page` is a non-markup expression; Rust name resolution and types are
  checked by `rustc`.
- Duplicate `path` values within one `<Router>` are rejected.
- `*` may only appear as the last `<Route>` child.
- `scroll` is `true`, `false`, or a non-markup boolean expression; `rustc`
  enforces the `bool` type through the typed route table.
- `guard` is a non-markup function path; `rustc` enforces the
  `fn() -> Option<&'static str>` signature through the typed route table.
- Redirect targets are not resolved by the compiler. The runtime re-matches
  each target; a target that matches no declared route leaves the range empty.

## 9. Development server

The dev server (`solarix dev`) must add SPA fallback:

- `GET /`, `GET /index.html`, `GET /__solarix/*`, and existing files under
  `public/` are served as today.
- Any other GET path (e.g. `/about`, `/post/42`) serves the active
  generation's `index.html` shell so the client router can take over.
- `GET` paths matching static assets under `public/` are served as files
  (existing behavior preserved).

This ensures direct URL loads and refreshes work during development.

## 10. Tests required

- Route matching: static, parameter (`:id`), composed paths
  (`/post/:id/comments/:cid`), fallback (`*`), declaration order.
- `use_params()` returns captured parameters; empty map when none.
- `use_query()` parses query string; empty map when none.
- `<Link>` click intercepts, calls `pushState`, navigates; non-intercepted
  anchors unaffected.
- `navigate()` programmatic navigation triggers page swap.
- `popstate` (back/forward) triggers navigation.
- Page replacement disposes old page effects/listeners; new page mounts fresh;
  no state survives between routes.
- Scroll restoration: off by default; `scroll={true}` saves/restores `scrollY`
  by path; back/forward restores saved scroll.
- Route guard: `None` allows navigation; `Some("/login")` redirects to that
  declared route; guard runs before mount.
- SSR renders only the route matching the request path.
- Hydration adopts the server-rendered page nodes (no duplicate DOM).
- Dev server SPA fallback serves `index.html` for non-asset paths.
- Compile-fail: dynamic `path`, dynamic `href`, duplicate paths, `*` not last,
  invalid `guard` signature.
- No `Send`/`Sync` promise; single-threaded reactivity preserved.

## 11. Gaps resolved during implementation

The gaps below were implementation decisions, not contract changes. They are
recorded here so the implementation and the normative sections above stay
consistent.

| Gap | Resolution |
|-----|------------|
| SSR entry point | The scaffold `src/server.rs` exposes `serve_route(render: fn(&str) -> String)`, which calls `solarix_cli::run_ssr_server`. The scaffold `src/bin/solarix-ssr.rs` defines `render_path(path)` with `solarix_ssr::with_router_path(path, \|\| solarix_ssr::into_html(App()))`. `SOLARIX_SSR_RENDER=1` renders once for static prerendering, using `/` or `SOLARIX_SSR_PATH`; otherwise the SSR child serves HTTP and renders the path of each request. |
| `RouteProps` type and compiler lowering | `<Router>`, `<Route>`, and `<Link>` are native reserved component names. The compiler validates them statically and lowers them directly to the runtime (`solarix_dom::router::Route` + `render_router` on the client, `solarix_ssr::Route` + `render_router` on SSR, and an `<a href>` with a direct listener for `<Link>`). User `RouteProps`/`LinkProps` declarations and stub `Router`/`Route`/`Link` functions are not called. Pages may return `DomNode` on the client and `String` or `TrustedHtml` on SSR; generated SSR fragments use `finish_html` to infer the component's return type, and route pages use `into_trusted_html`. |
| Route range and hydration markers | `<Router>` emits a dynamic range using the existing `rsN`/`reN` markers in sequential depth-first slot order, shared by client and SSR. The client hydrates the matched page into the existing range, validating marker identity/order and adopting server nodes through the existing hydration transaction. |
| Router state storage | Client state lives in `crates/solarix-dom/src/router.rs`, re-exported as `solarix::router` (WASM facade and prelude). It uses a `thread_local!` `RefCell<Option<RouterState>>` with signal-backed location snapshots, captured params/query, saved scroll offsets, and a cleanup token. Route matching and query parsing are shared in `crates/solarix-ssr/src/router.rs`, compiled for both SSR and WASM. |
| Link click handler | `<Link>` renders `<a href="...">` and registers a direct DOM `click` listener through the existing listener/owner-scope mechanism. `handle_link_click` ignores non-left clicks and Ctrl/Cmd/Shift/Alt clicks, calls `prevent_default`, pushes history, and swaps the route. External and non-`/` hrefs are left to the browser. Disposal removes the exact listener. |
| Dev and production fallback route | `serve_http` serves the active generation document for `/`, `/index.html`, and route-like paths; with an SSR child it proxies the request path so SSR renders the matched route, otherwise it serves the active shell. `is_route_path` rejects traversal, `/__solarix/*`, dotted asset filenames, `Cargo.toml`, `Cargo.lock`, and `solarix-ssr`. The SSR child applies the same route-path fallback for both development and production so direct loads and refreshes reach the router. |
| Guards | Guards are invoked once, synchronously and untracked (`untracked(guard)`) before mounting a page. `Some(path)` cancels the current navigation and re-matches the redirect target; redirect loops are bounded by the shared redirect limit, after which the range is empty. A wrong guard signature is rejected by `rustc` through the typed route table (`Option<fn() -> Option<&'static str>>`). |
| Scroll restoration | `scroll={true}` saves `window.scrollY` by pathname when leaving the route and restores it after the new page mounts, including on `popstate`. Restoration is skipped during hydration and never participates in SSR. The default is `scroll={false}` with no reads or writes. |
