# AGENTS.md — Solarix

**Project:** Solarix
**Target contract:** v0.2.0 development workflow, preserving the v0.1.0 runtime contract
**Rust edition:** 2024
**Targets:** WASM client + native Rust SSR
**Document status:** normative rules for AI agents and automated contributors.

This file defines how AI agents must understand, plan, modify, test, and document Solarix. It does not replace the technical specifications; it turns their decisions into operational rules and agent behavior.

---

## 1. Agent mission

You are working on **Solarix**, a Rust UI library/framework whose `.rs` components author declarative JSX-like markup with the `rsx!` procedural macro.

The `solarix-macros` procedural macro expands `rsx! { ... }` into ordinary Rust inline during compilation. The legacy `.rsx` compiler crate (`solarix-compiler` / `solarix-c`) has been removed. The Rust compiler (`rustc`) remains responsible for validating Rust syntax, types, visibility, lifetimes, ownership, and borrowing.

Solarix has two targets:

- **Client:** WASM, using the browser's real DOM through `wasm-bindgen` and `web-sys`.
- **SSR:** native Rust, producing HTML in a buffer/string.

The architecture is **fine-grained and has no Virtual DOM**. Components are constructed once per instance. Reactive updates execute effects associated with specific DOM targets or bounded dynamic ranges.

Your job is to implement this contract faithfully, not redesign the product based on personal preference.

## 2. Authority hierarchy

When in doubt, or when instructions conflict or differ, follow this order:

1. Explicit rules in this `AGENTS.md`.
2. `IMPLEMENTATION_CONTRACT_ADDENDUM.md` for normative decisions and previously resolved conflicts.
3. The specification for the affected subsystem.
4. `SOLARIX_ALL_SPECS.md`, as a generated consistency artifact only; it never overrides its source documents.
5. `IMPLEMENTATION_PLAN.md` and `IMPLEMENTATION_QUESTIONNAIRE.md`, subject to corrections made by the documents above.
6. Existing code and tests, which may reveal the current state but do not silently override the contract.
7. General conventions, external knowledge, and agent preferences.

### 2.1 Subsystem specifications

Read the corresponding specification before changing a subsystem:

| Area | Document |
|---|---|
| General contract and corrected decisions | `IMPLEMENTATION_CONTRACT_ADDENDUM.md` |
| Parser, scanner, AST, diagnostics, and code generation | `COMPILER_SPEC.md` |
| Components, props, children, and ownership | `COMPONENT_MODEL_SPEC.md` |
| Signals, effects, memos, and tracking | `REACTIVITY_SPEC.md` |
| Queue, flush, batching, and ordering | `SCHEDULER_SPEC.md` |
| Templates, slots, and DOM references | `DOM_RUNTIME_SPEC.md` |
| Conditionals, iterators, and ranges | `DYNAMIC_RANGES_AND_LISTS_SPEC.md` |
| Events and listener disposal | `EVENTS_SPEC.md` |
| SSR, markers, state, and hydration | `SSR_HYDRATION_SPEC.md` |
| Scopes, resources, and lifecycle | `MEMORY_LIFECYCLE_SPEC.md` |
| Development server, watcher, reload, and HMR | `DEV_SERVER_SPEC.md` |
| Client-side router: routes, params, query, navigation, SSR/hydration, dev fallback | `ROUTER_SPEC.md` |

If a specification is missing, incomplete, or contradictory, identify the gap and record the resolution in the normative documents before implementation. A material public-contract change requires an explicit owner decision; this branch's approved v0.2.0 decisions are recorded in `IMPLEMENTATION_CONTRACT_ADDENDUM.md`.

## 3. Non-negotiable v0.1.0 invariants

The following rules are mandatory. Do not weaken them to make implementation easier.

1. `rsx! { ... }` expands into ordinary Rust via `solarix-macros`; `rustc` remains the Rust compiler. `.rsx` files and `solarix-c` builds are removed.
2. The public component syntax is JSX-like, never a function call with a struct literal.
3. There are two targets: client DOM in WASM and native SSR.
4. There is no Virtual DOM, tree reconciliation, or tree diffing.
5. Each component executes once per instance; a signal update must not re-execute the component function.
6. Effects update exact targets: text nodes, attributes, properties, or bounded dynamic ranges.
7. Static nodes remain stable during ordinary reactive updates.
8. DOM handles are resolved once and retain stable identity; targets must not be rediscovered by child indices on every update.
9. Each dynamic range has stable start/end anchors that survive content replacement.
10. Lists replace the entire range; there is no keyed reconciliation or promise of stable per-item identity.
11. Each effect, listener, child component, and range belongs to an owner scope with deterministic disposal.
12. SSR and client share the AST, structural rules, traversal order, slot IDs, and marker semantics.
13. Hydration validates and adopts existing nodes; it does not create a second tree or silently repair arbitrary subtrees.
14. Props follow normal Rust ownership: no implicit cloning, duplicate evaluation, or hidden move errors.
15. `Children` is an owned, target-aware, one-shot payload; it does not implement unconditional `Clone`.
16. Reactivity is single-threaded and based on `Rc`, `Weak`, and `RefCell`; do not promise `Send`/`Sync`.
17. Compiler, DOM, SSR, or hydration failures must be explicit and diagnosable; never disguise them as success.

## 4. Public syntax and component model

### 4.1 JSX-like is the only public syntax

Expected form:

```rust
<Button disabled={props.disabled} primary={props.primary}>
    {props.label}
</Button>
```

Do not expose this as the public API:

```rust
Button(ButtonProps {
    disabled: props.disabled,
    primary: props.primary,
    label: props.label,
})
```

The second form may exist as Rust generated by the macro, but it is not public authoring syntax. Markup is written inside `rsx! { ... }` in ordinary `.rs` files.

### 4.2 Component resolution

- Native HTML tags use lowercase identifiers.
- Custom components begin with an uppercase letter.
- `<Card>` resolves to `Card` and `CardProps`.
- `<ui::Card>` resolves to `ui::Card` and `ui::CardProps`.
- Final name, type, and visibility resolution belongs to Rust and `rustc`.
- Do not invent dynamic runtime name resolution.

### 4.3 Props and ownership

- Props are typed Rust structs/values, not dynamic maps.
- Each prop expression is evaluated exactly once and in source order.
- Do not insert `.clone()` automatically.
- Do not generate defaults, spreading, forwarding, or implicit reactivity.
- Non-`Copy` values are moved according to normal Rust rules.
- Ordinary props are snapshots. A `ReadSignal<T>` or `Memo<T>` can remain reactive when read inside a tracked effect.
- If a closure must retain a value, respect `move` rules; sharing/cloning must be explicit in user code.

### 4.4 Children

- Synthesize `Children` only when child content is present.
- The receiving props struct must declare `pub children: Children`.
- Preserve child order.
- The representation is target-aware: DOM/scope on the client and safe structured output on SSR.
- The default consumption model is one-shot.
- Do not implement unconditional `Clone` for `Children`.
- Do not turn children into a VDOM or a generic reconciliation tree.

### 4.5 Roots and scope

- Each component has one root.
- The root's children may contain multiple siblings.
- Do not add fragments or multiple component roots in v0.1.0.
- A component instance is created inside an owner scope.

## 5. `rsx!` macro rules (v0.3.0)

The public markup entry point is the `rsx!` procedural macro in `solarix-macros`. It is **not** a complete Rust parser or type checker. Rust expressions inside `{ ... }` slots are preserved as tokens and passed to `rustc`.

### 5.1 Parsing and spans

- The macro receives `proc_macro` tokens and reconstructs a markup source string with a conservative spacing heuristic.
- Markup is entered only at documented expression-start positions; `a < b`, generics, and turbofish remain Rust.
- Nested `rsx! { ... }` inside a slot expression is preserved for `rustc` to expand later and counts as range output.
- Structural markup errors use `compile_error!` with a span mapped back to the offending token in the `.rs` source.
- Fragments (`<>...</>`) and multiple roots remain unsupported.

### 5.2 Code generation

- Code generation runs for both targets from the same source: client (`wasm32`) and SSR (native), selected by `#[cfg]` branches in the emitted expression.
- Slot IDs are sequential, deterministic, and depth-first per `rsx!` invocation (component template). Client and SSR emit identical `solarix:v1:t*/te*/rs*/re*` marker IDs for the same template.
- Generated code uses fully qualified paths and produces ordinary Rust.
- Components lower to typed props struct literals; Children lowers to `Children::deferred` (client) / `Children::from_trusted_html` (SSR).
- `<Router>`, `<Route>`, `<Link>` lower to the router runtime; a second `<Router>` in one template root is `E-ROUTE-MULTIPLE-ROUTERS`.

### 5.3 Diagnostics and legacy tools

- Diagnose malformed/unbalanced tags, mismatched closing names, duplicate attributes/props, void-element children, unterminated slots, empty/unsupported expression categories, unsupported directives/modifiers, invalid spread syntax, and ambiguous `<`.
- `solarix-c`, `.rsx` file compilation, `css!`, `.rsx` `mod` pre-passes, and the `solarix-compiler` crate are removed.
- Authors use native Rust `mod` declarations and `include_str!`/other Rust mechanisms instead of `css!`.
- `solarix-cli` mirrors `.rs` sources into `src/generated/{client,ssr}/`, discovers native `mod name;` declarations, and observes `.rs` and `.css` files. No `solarix-c` binary or compiler crate exists.

## 6. Reactivity and scheduler

### 6.1 Model

- Single-threaded runtime using `Rc`/`Weak`/`RefCell`.
- Do not introduce DOM dependencies into the reactivity crate.
- Do not promise `Send`/`Sync`.
- Tracked reads register dependencies with the active effect.
- The tracking context must be installed/restored using an RAII guard.
- Before re-running an effect, detach its old dependencies; rebuild dependencies from reads during the new execution.
- Signals hold weak subscriber references; do not create strong signal-effect cycles.

### 6.2 Reference API

Preserve the conceptual contract of this API unless deliberately changed and documented:

```rust
create_signal<T: 'static>(value: T) -> (ReadSignal<T>, WriteSignal<T>);
ReadSignal<T: Clone>::get() -> T;
WriteSignal<T>::set(value: T);
WriteSignal<T>::update<F: FnOnce(&mut T)>(&self, f: F);
create_effect<F: FnMut() + 'static>(f: F) -> EffectHandle;
create_memo<T, F>(f: F) -> Memo<T>
where
    T: PartialEq + Clone + 'static,
    F: FnMut() -> T + 'static;
Memo<T: Clone>::get() -> T;
untracked(FnOnce() -> R) -> R;
batch(FnOnce() -> R) -> R;
EffectHandle::dispose();
```

Do not change public signatures merely to accommodate an internal implementation without evaluating API impact and updating examples, tests, and documentation.

### 6.3 Borrow safety

- Never execute user callbacks while an internal `RefCell` borrow of a signal/effect is held.
- During a write: mutate and copy subscribers under a short borrow; release the borrow; only then schedule.
- `update` must release its mutable borrow before notifying.
- Do not allow unsafe recursive reads/writes of the same signal from inside the `update` closure.
- Memos compute outside the internal borrow; notify dependents only when the value changes according to `PartialEq`.

### 6.4 Scheduler

Effect states: `Clean`, `Queued`, `Running`, `Disposed`.

- FIFO queue ordered by first invalidation.
- An effect appears in the queue at most once.
- Repeated invalidations while queued are coalesced.
- Invalidation while `Running` requests one later execution; it never invokes the effect recursively.
- Writes during a flush append work to the end of the current flush queue.
- Effects already queued retain their order.
- The outer flush drains the queue until it is empty or reaches the safety budget.
- If the budget is exceeded, emit a cycle diagnostic; never silently discard work.
- Nested `batch` calls request a flush only when the outermost batch exits.
- Browser WASM schedules at most one pending microtask; the native adapter must support deterministic manual flushing in tests.
- RAII must restore tracking, running, batch, and scheduler state during unwinding.
- The scheduler's panic policy must be documented and tested in both adapters: native Rust panics unwind through RAII; `wasm32-unknown-unknown` cannot recover arbitrary Rust panics, so recoverable client failures must use `Result`/`JsValue`.

Do not promise global topological ordering among arbitrary effects; the guarantee is FIFO by first invalidation.

## 7. DOM, templates, and ranges

### 7.1 Templates and handles

- The compiler generates static HTML and a deterministic slot manifest.
- On the client, create an HTML `<template>`, set its static HTML, and deeply clone `template.content()`.
- Do not use `DOMParser` in the normal template path.
- Perform one deterministic preorder resolution to obtain typed handles.
- After resolution, effects capture exact `Text`, `Element`, or anchor references.
- Child indices and positional navigation may only be used during initial resolution of a known static structure.
- Never use indices or `first_child`/`next_sibling` as runtime identity during updates.
- A missing or incorrectly typed slot is an error; do not guess another target.

### 7.2 Mutation

- Dynamic text must have a dedicated `Text` node.
- Attributes update the exact element.
- Boolean attributes use presence/absence.
- DOM properties use typed mapping; do not indiscriminately convert everything to strings.
- DOM operations that can fail return `Result`.
- If a managed node is externally removed/reparented, report a stale/detached handle. Do not retarget the effect to a sibling.
- Arbitrary external DOM mutation is not reactive in v0.1.0.

### 7.3 Dynamic ranges

Every range has stable start/end anchors and a `RangeHandle` identifying its parent, anchors, slot, and current scope.

Replacement must follow this transaction:

1. Evaluate the new expression and build pending output in a new scope.
2. Validate that the anchors are still in the expected parent and in the correct order.
3. Dispose the old scope.
4. Remove only the nodes strictly between the anchors.
5. Insert the new output immediately before the end anchor, preserving order.
6. Associate the new scope with the range.
7. If preparation fails, dispose the pending scope and keep the old content.

Never remove the anchors, clear the entire parent, or rediscover the range using old indices.

### 7.4 Conditionals and lists

- `if` expressions and iterator expressions may occupy dynamic child slots.
- Branches must produce node/range types compatible with the contract.
- Iterators render in iteration order.
- Each item receives a child scope.
- An update replaces the entire range; item components are recreated and old resources are disposed.
- `key` has no special semantics in v0.1.0 unless it is an ordinary prop declared by the component.
- Do not implement keyed diffing, keyed moves, or stable item identity.
- Invalidation of a range effect during its own commit must be scheduled for a later pass.

## 8. Events

- Events on native elements create direct DOM listeners; do not use event delegation in v0.1.0.
- Event-looking attributes on custom components are ordinary Rust props.
- Defaults: `capture=false`, `passive=false`, `once=false`.
- Do not implicitly call `prevent_default` or `stop_propagation`.
- Preserve native capture, target, and bubble semantics.
- Unsupported modifiers must produce an error; do not ignore or infer them.
- A listener handle must retain the `Closure`, target, event name, and options required for removal.
- The owner scope must remove the exact listener and release the closure on disposal.
- Unconditional `Closure::forget()` is forbidden.
- Disposal must be idempotent, including for `once` listeners already removed by the browser.
- Target casts must be explicit and fallible.

## 9. SSR and hydration

### 9.1 SSR

- SSR runs in native Rust and writes to a buffer/string.
- Reuse the AST, slot manifest, traversal, IDs, and shared rules used by the client.
- Escape text, quoted attributes, and JSON payloads according to context.
- Protect payloads inside `<script>` from script-closing sequences.
- Never concatenate untrusted input as raw HTML.
- Serialize only explicitly registered state, using a stable key and serializable value.
- Do not automatically serialize all signals or props.
- Duplicate keys and unsupported values must fail explicitly.

### 9.2 Determinism

Hydratable output must not depend on independent randomness, independent clock reads, nondeterministic map iteration, environment branches that change structure, or unregistered server-only state. Environment-specific regions must be explicitly client-only or outside the hydration guarantee.

### 9.3 Markers

- Markers are deterministic, sequential, depth-first, and scoped to the root.
- They must distinguish at least dynamic text slots and dynamic child ranges; root/component boundaries where needed.
- The protocol is versioned.
- Client and SSR must agree on slot order, identity, type, and boundaries.

### 9.4 Hydration

Required order:

1. Read and validate the state payload and protocol version.
2. Resolve the expected root and slot manifest.
3. Traverse the existing DOM once to locate markers and expected elements.
4. Validate node types, tag/namespace, marker identity/order, and range boundaries.
5. Create stable handles for the existing nodes.
6. Adopt existing range content.
7. Only after complete structural validation, attach effects and listeners.
8. Mark the root as hydrated.

- Hydration reuses the same DOM objects produced by the server.
- Never clone a second tree.
- No listener/effect may become active before complete validation.
- Strict failure is the default: the root remains unhydrated and a structured diagnostic is reported.
- Client-side remount is allowed only as an explicit root-level recovery, after disposing partial resources, replacing only the root container's contents, and reporting that hydration was abandoned.
- Do not silently patch subtrees or report partial success.

## 10. Ownership, cleanup, and memory safety

- Scopes form a descendant ownership tree.
- A parent owns child scopes; child resources must not strongly own their parent.
- Effects, listeners, nested components, and ranges register with the active owner.
- Owner installation/restoration must use an RAII guard.
- If a resource is created without an owner, return an explicit handle or clearly document who disposes it; never allow a silent leak.
- Construction that returns an error, and native construction that panics, must dispose resources already registered in the incomplete scope. The WASM target does not promise recovery from an arbitrary Rust panic; its recoverable construction paths must return an explicit error before activation.
- `dispose()` must be idempotent.
- Once disposal begins, reject new registrations and prevent future effect execution.
- Disposal must traverse descendants and deterministically release listeners, effects, ranges, callbacks, and DOM references.
- A cleanup failure must not prevent attempts to release the remaining resources.
- Do not allow callbacks retained after disposal, queues to resurrect disposed effects, listeners after unmount, or stale handles after replacement.

## 11. v0.1.0 scope: do not implement without approval

The following items are explicitly out of scope. Do not introduce them for convenience or advertise them as supported:

- Fragments or multiple roots per component.
- Automatic prop spreading/forwarding with known field expansion. The opt-in `SpreadProps` trait for native element spreading (`{...props}`) is supported in v0.3.0.
- `if:` and `for:` directives.
- Keyed reconciliation, keyed moves, or stable item identity.
- Streaming SSR or Suspense.
- Router.
- Global state.
- CSS-in-JS.
- Workers, multithreading, or `Send`/`Sync` guarantees.
- Native desktop/mobile targets.
- Automatic prop generation, defaults, or implicit clones.
- A complete Rust parser, macro expansion, or markup acceptance at arbitrary expression positions.
- Automatic repeated consumption of `Children` or implicit render factories.
- Component re-execution as an update strategy.

A future idea may be recorded as a proposal, but it must not enter the implementation without an explicit decision and contract update.

### 11.1 v0.2.0/v0.3.0 development tooling

The v0.2.0 branch is authorized to implement the development workflow in
`DEV_SERVER_SPEC.md` with exactly one new package, `solarix-cli`. That
host-only package contains the scaffold, supervisor, HTTP server, watcher,
WebSocket protocol, diagnostics, reload, and root-scoped HMR. Do not split
these responsibilities into additional crates without a new contract
decision.

The supported consumer path is `solarix new` followed by `cargo run` in the
generated one-package application. The workflow includes automatic client/SSR
generation, WASM/`wasm-bindgen` assets, a health-checked native SSR child,
atomic generations, structured terminal/browser diagnostics, full reload, and
root-scoped hot replacement.

The branch is also authorized to implement `solarix build` as specified in
`DEV_SERVER_SPEC.md`: it writes the deployable application to
`target/solarix/build/` in the mode from `solarix.toml [build] mode` (`ssr`
default, `static` for prerendered output). The scaffold's root `index.html`
is a clean shell with no development code — the development server injects
its bootstrap, overlay, and state payload at serve time, and the build
resolves the same file for production. Development tokens in the shell must
fail the build with an explicit diagnostic.

The branch is also authorized to implement a client-side router as specified
in `ROUTER_SPEC.md`: native `<Router>`, `<Route path="/">`, `<Link href="/">`,
`use_params()`, `use_query()`, and `navigate()` in `.rsx`, with SSR rendering
the route matching the request path and the client hydrating and taking over.
The router reuses the existing dynamic-range mechanism for page swaps and does
not preserve page state between routes.

v0.3.0 additionally replaces `.rsx` compilation with the `rsx!` proc macro,
adds the opt-in `SpreadProps` trait for native element prop spreading,
owner-scoped `createContext`/`useContext`, and `createStore` as a thin
`create_signal` alias. Fragments, keyed reconciliation, Suspense, streaming SSR,
and automatic component prop spreading remain out of scope.

These features are development tooling and do not relax the v0.1.0 runtime
invariants. In particular, hot replacement must dispose the old root before
activating the new one, must not introduce a Virtual DOM or keyed
reconciliation, and must not preserve arbitrary signals, memos, props,
component identity, list identity, or `Children` by inspecting private runtime
state. There is no automatic HMR state serialization in v0.2.0.

The development event protocol is versioned JSON `solarix-dev/v1`. The browser
bootstrap exposes `mount`, `hydrate`, and `dispose`, and hydration remains
strict. A failed build preserves the active generation; a failed HMR falls
back to full reload. The browser may retain an internal compiled WASM module,
but no old instance, closure, listener, effect, range, or root reference may
remain active.

The v0.2.0 operational decisions are fixed as follows:

- `dispose` releases resources only; `unmount` releases resources and removes
  the exact root DOM node. Root HMR performs both before mounting the new root.
- Native `create_effect` runs synchronously on creation. Native writes outside a
  batch flush synchronously; writes inside a batch flush when the outer batch
  exits. WASM writes schedule one microtask.
- A cleanup panic is captured while the remaining cleanups run; native
  cleanup panics are returned as `ScopeDisposeError::CleanupPanicked` after
  the cleanup pass. Recoverable WASM construction errors remain
  `Result`/`JsValue` values.
- The generation manifest and WebSocket envelopes are versioned JSON schemas.
  Unknown fields are tolerated for forward compatibility; unknown protocol or
  message versions are rejected.
- The supervisor uses a polling watcher when a native filesystem watcher is
  unavailable, ignores generated/target/.git paths, and publishes only the
  newest completed generation.

## 12. Mandatory workflow

Before editing:

1. Inspect the actual repository structure, existing crates, `Cargo.toml`, examples, tests, and relevant documentation.
2. Read this file and the specification for the affected subsystem.
3. Identify the normative rule the change implements.
4. Determine impacts on public API, ownership, client, SSR, hydration, compiler, and compatibility.
5. If the task conflicts with a MUST/MUST NOT rule, stop and explain the conflict before implementing an architectural change.

During implementation:

1. Make the smallest coherent change that satisfies the contract.
2. Prefer explicit types, explicit states, typed errors, and visible ownership.
3. Preserve source spans and diagnostic messages in the compiler.
4. Do not duplicate rules between client and SSR when they are meant to be shared.
5. Do not hide failures with `unwrap()`/`expect()` in paths that process user input, external DOM, hydration, or fallible operations. If an `expect()` is truly an internal invariant, document why it cannot be violated.
6. Do not add dependencies without a demonstrable need; explain the reason and impact.
7. Do not change public API, syntax, marker protocol, or runtime guarantees without updating the affected documents.
8. Do not bundle broad refactors with an unrelated localized fix.
9. Do not use placeholder code to claim a feature is complete.
10. Do not claim support for a target unless that target has been compiled and tested.

After implementation:

1. Run relevant tests and the formatting/lint checks available in the repository.
2. Run `cargo check`/build for affected targets when the project configuration allows it.
3. For compiler changes, add compile-pass and compile-fail fixtures.
4. For reactivity/scheduler changes, test reentrancy, invalidation during execution, deduplication, batching, disposal, and panic safety.
5. For DOM/range changes, test node identity, stable anchors, detached handles, and effect/listener cleanup.
6. For events, test propagation, cancellation, `once`, and closure release.
7. For SSR/hydration, test escaping, determinism, marker parity, identity preservation, and failure without partial listeners.
8. Report exactly what was run, what passed, what failed, and what could not be run.
9. Never say tests passed if you did not run them.

## 13. Testing and quality rules

Tests are part of the contract, not an optional later step.

- Cover public behavior and critical internal invariants.
- Prefer deterministic tests; native scheduler tests must not depend on wall-clock time.
- Also test negative cases: parser errors, invalid moves, duplicate children consumption, incorrect slots, missing/duplicate markers, incompatible hydration, and use-after-dispose.
- Test construction failures and cleanup, not only the happy path.
- Avoid tests that validate incidental implementation details instead of documented guarantees.
- If a guarantee cannot yet be tested due to missing infrastructure, state the limitation and do not present it as proven.

### Minimum release gates

Before considering v0.1.0 ready, tests must exist for:

- Parser ambiguities involving `<`, generics, turbofish, closures, macros, strings, comments, and lifetimes.
- Moved/reused props and duplicate evaluation.
- Duplicate consumption of `Children`.
- Reentrant effects and writes during flush.
- DOM identity and no retargeting to siblings.
- Stable anchors and cleanup of old ranges/listeners/effects.
- Capture, bubble, cancellation, `once`, and event cleanup.
- Marker parity and determinism between SSR and client.
- Hydration with missing, duplicate, reordered markers, incorrect types, and extra nodes.
- Hydration failure without active listeners or duplicated DOM.

Before considering v0.2.0 ready, tests must also exist for:

- `solarix new`, `solarix init`, and scaffolded `cargo run` startup;
- one-source client/SSR generation and atomic asset publication;
- watcher debounce, stale-generation suppression, and clean shutdown;
- native SSR child health checks and process swapping;
- `solarix-dev/v1` WebSocket handshake, reconnect, and ordering;
- generated-Rust-to-`.rsx` source mapping for Rust diagnostics;
- browser overlay, full reload, root HMR, and HMR fallback;
- disposal of old effects, listeners, ranges, callbacks, and root handles;
- production exclusion of watcher, WebSocket, overlay, reload, HMR, and source
  diagnostics.
- `scripts/verify-v030-e2e.sh` passes for the host workflow and HTTP/WebSocket
  generation flow;
- `scripts/verify-v030-browser-e2e.sh` passes with ChromeDriver for real root
  mount, HMR disposal/activation, and HMR event classification;
- `scripts/verify-v030-production.sh` passes, proving production WASM
  dependency and development-identifier exclusion;
- `scripts/verify-v030-release.sh` passes, packaging all six packages and
  rehearsing publication with `cargo publish --dry-run` for the three base
  packages (`solarix-reactivity`, `solarix-ssr`, `solarix-macros`) plus any
  dependent package whose `0.2.0` workspace dependencies exist on crates.io
  (all six once the `0.3.0` versions are published);
- `scripts/verify-v030-build.sh` passes, proving `solarix build` output
  structure, absence of development material, production binary serving, and
  real browser hydration of the prerendered static export;
- `scripts/verify-v030-router.sh` passes, proving route matching, parameter
  capture, query string reading, `<Link>` navigation with `pushState`,
  `popstate`, scroll restoration, client guards, page replacement disposal,
  SSR route rendering, hydration parity, and the development server SPA
  fallback;
- HTTP traversal, binary assets, MIME types, complete TOML parsing, WebSocket
  frame limits, protocol errors, and Cargo JSON diagnostic remapping have
  dedicated assertions.

## 14. Contract changes

A contract change is not an ordinary refactor.

If a task requires changing a normative rule:

1. Explain which current rule will change and why.
2. List consequences for API, compiler, runtime, client, SSR, hydration, ownership, and compatibility.
3. Present alternatives and trade-offs when more than one plausible solution exists.
4. Wait for explicit approval before implementing the change, unless the task clearly authorizes it.
5. Update, in the same change set, this `AGENTS.md`, the subsystem specification, `IMPLEMENTATION_CONTRACT_ADDENDUM.md`, the plan/questionnaire where present, examples, and tests.
6. Remove contradictions and record the decision and its rationale.

An implementation that contradicts the specification must not be treated as a new specification merely because it already exists in code.

## 15. Dependencies, versions, and external research

- Do not assume crate versions, APIs, or compatibility based only on model memory.
- Check `Cargo.toml`, `Cargo.lock`, and documentation for the versions actually used.
- Before adding or upgrading dependencies, verify maintenance, license, WASM/native compatibility, size, and architectural impact.
- Do not introduce a dependency that brings a Virtual DOM, concurrent runtime, or abstraction incompatible with Solarix decisions without explicit approval.
- Distinguish verified facts, hypotheses, and proposals.

## 16. Security and robustness

- Treat `.rsx`, attributes, text, SSR payloads, and hydration data as potentially untrusted input.
- Apply context-sensitive escaping; never use raw HTML concatenation to bypass the template system.
- Validate markers, versions, and structure before activating effects/listeners.
- Do not trust DOM indices persisted across dynamic mutations.
- Do not retain closures, callbacks, or DOM references after disposal.
- Do not suppress parser, scheduler, DOM, or hydration errors.
- Do not turn structural errors into silent fallbacks.

## 17. Agent communication

When completing a task, respond objectively and verifiably, including:

1. **What changed:** files/modules and implemented behavior.
2. **Contract compliance:** which invariants/specifications were applied.
3. **Validation:** commands executed and actual results.
4. **Limitations:** tests not run, targets not validated, or remaining gaps.
5. **Documentation:** specifications updated, or justification for leaving them unchanged.

Do not use phrases such as “100% complete,” “fully functional,” “production-ready,” or “all tests passed” without concrete evidence.

## 18. Final rule

**Preserve the contract before optimizing. Preserve ownership before simplifying. Preserve node identity before updating the DOM. Validate before hydrating. Test before declaring completion.**

When you are unsure whether a decision is allowed, do not invent an answer: consult the specifications, inspect the actual code, and make the uncertainty explicit.
