> Historical planning document. The v0.3.0 contract replaces `.rsx` files and `solarix-c` with the `rsx!` macro in `.rs` files. See `MIGRATION_GUIDE_v0.4.0.md` and `AGENTS.md` for the current rules.

# Solarix — Implementation Decisions Questionnaire

**Baseline contract:** `0.1.0`
**Development extension:** `0.2.0`
**Status:** v0.1.0 decisions closed; v0.2.0 development decisions approved
**License:** Apache-2.0
**Companions:** `IMPLEMENTATION_PLAN.md`, `DEV_SERVER_SPEC.md`

> This questionnaire records the frozen v0.1.0 baseline and the approved v0.2.0 development extension. It is not an open brainstorming document. The answers below are normative. The implementation must not reinterpret them independently.

---

## 1. Product and source model

### 1.1 What is Solarix?

**Decision:** Solarix is a Rust web UI library whose `.rsx` source combines Rust with JSX-like HTML markup. `solarix-c` transpiles `.rsx` into ordinary `.rs`; `rustc` then compiles the generated source.

### 1.2 What does the renderer target?

**Decision:** The client target is WebAssembly (`wasm32-unknown-unknown`) and manipulates the real browser DOM through `wasm-bindgen` and `web-sys`. The server target is native Rust and emits HTML strings. There is no Virtual DOM.

### 1.3 Is `.rsx` a separate programming language?

**Decision:** No. Rust remains the host language. Solarix adds a constrained markup grammar in Rust expression positions. Rust expressions are preserved and type-checked by `rustc`.

### 1.4 What happens when syntax is unsupported?

**Decision:** The compiler emits a source-located error with an actionable explanation. It must not silently transform unsupported syntax into a different behavior.

---

## 2. Components and props

### 2.1 Are typed props supported in v0.1.0?

**Decision: YES.** Props are ordinary, statically typed Rust structs declared by the consumer.

```rust
pub struct ButtonProps {
    pub disabled: bool,
    pub primary: bool,
    pub children: Children,
}

pub fn Button(props: ButtonProps) -> DomNode {
    <button disabled={props.disabled} class={if props.primary { "primary" } else { "secondary" }}>
        {props.children}
    </button>
}
```

### 2.2 What syntax invokes a component?

**Decision:** JSX-like custom component elements are required in v0.1.0. The consumer writes:

```rust
<div>
    <Button disabled={props.disabled} primary={props.primary}>
        {props.label}
    </Button>
</div>
```

The consumer must not be required to write `Button(ButtonProps { ... })` inside a Rust expression. That form may exist as generated output, but it is not the public `.rsx` call-site syntax.

### 2.3 How does a custom tag resolve to Rust symbols?

**Decision:** Use the deterministic naming convention:

- `<Button ...>` resolves to function `Button` and props struct `ButtonProps` in the same scope.
- `<ui::Button ...>` resolves to `ui::Button` and `ui::ButtonProps`.
- Uppercase initial identifies a custom component; lowercase standard HTML names identify native elements.
- The component function accepts one matching props struct and returns the active target's node type.
- No runtime registry or reflection is required. The compiler emits a normal Rust function call and lets `rustc` type-check it.

### 2.4 How are attributes mapped to props?

**Decision:** Each custom component attribute maps directly to a Rust field with the same identifier:

```rust
<Avatar user_id={props.user_id} size={32} disabled={false} />
```

Conceptually generates:

```rust
Avatar(AvatarProps {
    user_id: props.user_id,
    size: 32,
    disabled: false,
})
```

Custom component attributes use Rust field naming and Rust expression values. They do not use HTML attribute normalization. Duplicate props, invalid field identifiers, and unsupported spread syntax are errors. Missing/unknown fields must be caught by `rustc` and should receive compiler diagnostics when feasible.

### 2.5 How are children passed?

**Decision:** JSX-style nested content maps to the reserved `children` props field. A component receiving children declares `pub children: Children`:

```rust
pub struct ButtonProps {
    pub children: Children,
}
```

The compiler builds the target-aware `solarix::Children` payload from text, dynamic expressions, native elements, and nested components. Components render it with `{props.children}`. A component with no child content receives no implicit `children` field. Passing children to a props type without a `children` field is an error.

`Children` is a rendering payload abstraction, not a Virtual DOM: it is not diffed or reconciled. Its client and SSR representations are target-specific and are re-exported through the facade.

### 2.6 Are component props reactive automatically?

**Decision: NO.** Props are ordinary Rust values. A dynamic update occurs only when an expression reads a Solarix signal/memo in an active generated effect. Event callbacks and ownership follow ordinary Rust rules; the compiler must not clone values implicitly.

### 2.7 Are component tags case-sensitive?

**Decision:** Yes. Lowercase standard HTML tags are native elements. Uppercase component names and qualified uppercase paths are custom components. Lowercase custom component tags are not supported in v0.1.0 because they conflict with HTML element names.

### 2.8 Are fragments and multiple roots supported?

**Decision: NO.** A component has one root element in v0.1.0. Children may contain multiple sibling nodes because they are carried in the `Children` payload; this does not permit a component to return multiple roots.

### 2.9 Does a component function rerun after a signal changes?

**Decision: NO.** It runs once per component instance. Generated effects update exact text nodes, supported attributes, or dynamic child ranges.


## 3. DOM representation and operations

### 3.1 What represents a browser DOM node?

**Decision:** A custom wrapper:

```rust
pub struct DomNode(web_sys::Node);
```

The inner field is private. `DomNode` is a client/WASM type and is not used as the native SSR output type.

### 3.2 How is a static template cloned?

**Decision:** Create a native `<template>` element, set its `inner_html`, and deep-clone `template.content()`. Do not use `DOMParser` for the normal template path.

Canonical lower-level signature:

```rust
pub fn clone_template(html: &str) -> Result<DomNode, JsValue>;
```

### 3.3 What navigation helpers are required?

**Decision:**

```rust
pub fn first_child(&self) -> Option<DomNode>;
pub fn next_sibling(&self) -> Option<DomNode>;
```

Additional navigation APIs are deferred unless a tested v0.1.0 compiler output requires them.

### 3.4 What mutation helpers are required?

**Decision:** Text-node mutation, setting/removing attributes, and setting supported DOM properties are required. Operations that can fail return `Result<(), JsValue>`. Dynamic text slots target dedicated text nodes so they cannot erase adjacent elements.

### 3.5 What `web-sys` features are enabled?

**Decision:** Begin with the minimum required set: `Document`, `Element`, `Node`, `Text`, `HtmlElement`, `HtmlTemplateElement`, `EventTarget`, `Event`, `Window`, and `HtmlInputElement`. Add event-specific interfaces only when the implementation or examples need them.

### 3.6 How are event listeners stored and removed?

**Decision:** `add_event_listener` returns an owning cleanup handle. The handle retains the `Closure`, removes the listener, and releases the closure on disposal/drop. Do not call `.forget()` unconditionally.

```rust
pub fn add_event_listener<F>(
    element: &DomNode,
    event: &str,
    handler: F,
) -> Result<EventListenerHandle, JsValue>
where
    F: FnMut(web_sys::Event) + 'static;
```

Event-target casts are explicit in user code.

---

## 4. `.rsx` grammar

### 4.1 Which elements are supported?

**Decision:** Standard lowercase HTML elements, uppercase custom component tags, qualified uppercase component paths, nested elements, and self-closing elements. Opening and closing names must match. Void HTML elements cannot have children. Exactly one root element is allowed per component.

### 4.2 Are custom component tags supported?

**Decision: YES.** Uppercase component tags and qualified uppercase paths are supported. `<Button ...>children</Button>` resolves to `Button` plus `ButtonProps` and compiles to a normal Rust function call. Components must not be invoked manually inside `{...}` at the public call site.

### 4.3 Are static attributes supported?

**Decision: YES.** Quoted string attributes and boolean attributes are supported. Duplicate attributes are errors.

### 4.4 Are dynamic attributes supported?

**Decision: YES.** The form is `attribute={rust_expression}`. Boolean attributes accept `bool`; string attributes accept string-like values. Other types require explicit conversion. Spread attributes are not supported.

### 4.5 Are dynamic text expressions supported?

**Decision: YES.** Use `{rust_expression}` in element content. The expression must satisfy the documented display conversion contract or explicitly call `.to_string()`.

### 4.6 Are event attributes supported?

**Decision: YES.** Use `onClick={move |event| ...}`, `onInput={...}`, etc. The compiler maps the attribute to a direct DOM listener. The handler must match the runtime's event closure contract.

### 4.7 Are Rust `if` expressions supported?

**Decision: YES, inside dynamic slots.** Both branches must produce the supported node representation. Changes replace the relevant dynamic range; they do not run a Virtual DOM diff.

### 4.8 Are Rust iterator expressions supported?

**Decision: YES, inside dynamic slots, with limitations.** The expression must produce the supported node collection. On rerun, Solarix replaces the dynamic range. Keyed reconciliation, stable per-item state, and incremental diffing are not guaranteed.

### 4.9 Are `if:` and `for:` directives supported?

**Decision: NO.** Use Rust `if` and iterator expressions inside `{...}`.

### 4.10 Are fragments supported?

**Decision: NO.** One root element only. Empty fragments and multiple root nodes are deferred.

### 4.11 How are braces parsed?

**Decision:** Use a Rust-aware balanced-brace scanner that accounts for nested delimiters, normal/raw strings, escapes, character literals/lifetimes, line/block comments, and closures. Regex-only parsing is prohibited.

---

## 5. Compiler and generated Rust

### 5.1 What parser strategy is used?

**Decision:** Hand-written recursive descent for markup, plus a dedicated Rust-aware expression scanner. The compiler preserves Rust expression slices and leaves Rust type checking to `rustc`.

### 5.2 How are runtime crates referenced?

**Decision:** Generated code uses fully qualified paths such as `solarix_dom::...` and `solarix_reactivity::...`. It does not inject wildcard imports or depend on a consumer's aliases.

### 5.3 What is the CLI?

**Decision:**

```bash
solarix-c --target client input.rsx -o output.rs
solarix-c --target ssr input.rsx -o output.rs
```

`--target` accepts only `client` or `ssr`. Input and output are required. Invalid input or I/O failures return a non-zero exit code and a source-located diagnostic where applicable.

### 5.4 How are dynamic slot IDs assigned?

**Decision:** Sequential deterministic IDs, starting at zero for each component, in depth-first source order. Client and SSR backends use the same traversal algorithm. IDs are scoped to a component/root instance or otherwise collision-safe.

### 5.5 How is static HTML emitted on the client?

**Decision:** Emit a static template, clone it once per component instance, navigate to generated target nodes/anchors, then attach effects and listeners. Do not recreate static DOM on reactive updates.

### 5.6 How is SSR HTML emitted?

**Decision:** Use `String::with_capacity` and `push_str`, not nested `format!()` calls as the primary emission strategy. Escape dynamic text and attribute values.

### 5.7 How are diagnostics handled?

**Decision:** Compiler diagnostics include source file, line, column, and an actionable message. Malformed tags, unsupported syntax, invalid attribute forms, and unsupported expression result categories must fail compilation.

---

## 6. Reactive runtime

### 6.1 What is the concurrency model?

**Decision:** Single-threaded `Rc`/`Weak`/`RefCell`. No `Arc<Mutex>`, `Send`, or `Sync` contract. The core must remain testable on native Rust.

### 6.2 What is the public API?

**Decision:**

```rust
pub fn create_signal<T: 'static>(value: T) -> (ReadSignal<T>, WriteSignal<T>);

impl<T: Clone + 'static> ReadSignal<T> {
    pub fn get(&self) -> T;
}

impl<T: 'static> WriteSignal<T> {
    pub fn set(&self, value: T);
    pub fn update<F: FnOnce(&mut T)>(&self, f: F);
}

pub fn create_effect<F: FnMut() + 'static>(f: F) -> EffectHandle;

pub fn create_memo<T, F>(f: F) -> Memo<T>
where
    T: PartialEq + Clone + 'static,
    F: FnMut() -> T + 'static;

impl<T: Clone + 'static> Memo<T> {
    pub fn get(&self) -> T;
}

pub fn untracked<F: FnOnce() -> R, R>(f: F) -> R;
pub fn batch<F: FnOnce() -> R, R>(f: F) -> R;

impl EffectHandle {
    pub fn dispose(&self);
}
```

`Memo::get()` is canonical. If an alias is provided, it must be documented and tested.

### 6.3 How are dependencies tracked?

**Decision:** A thread-local active effect is set using an RAII guard. Signal reads register the current effect. Each effect owns a record of its dependencies. Before rerun, old subscriptions are detached and new reads are tracked.

### 6.4 How are subscribers stored?

**Decision:** Signals store weak subscriber references to avoid strong reference cycles. Dead weak references are removed during notification/compaction and disposal.

### 6.5 How are effects scheduled?

**Decision:** Browser changes enqueue dirty effects and schedule one microtask flush. Writes in the same tick are coalesced. Native tests use a deterministic synchronous/manual scheduler. Effects are deduplicated in the pending queue.

### 6.6 What does `batch` do?

**Decision:** Nested batches increment a depth counter. Effects flush once when the outermost batch exits. RAII must restore the depth during unwinding.

### 6.7 What does `untracked` do?

**Decision:** Temporarily disables dependency tracking and restores the previous tracking context after the closure returns or unwinds.

### 6.8 What are memo semantics?

**Decision:** Recompute on dependency changes and notify downstream subscribers only when the new value differs from the cached value (`PartialEq`).

### 6.9 How does disposal work?

**Decision:** `EffectHandle::dispose()` is idempotent, detaches every dependency, removes pending work, and prevents future runs. DOM listeners have equivalent explicit cleanup handles. `Drop` is best-effort, not the only documented cleanup mechanism.

### 6.10 What about panics and re-entrancy?

**Decision:** Native effect panics unwind and RAII guards restore tracking,
running, batch and scheduler state; the panic is not swallowed. The browser
`wasm32-unknown-unknown` target cannot recover arbitrary Rust panics, so
recoverable DOM/hydration construction failures use `Result`/`JsValue` and are
tested for cleanup. Recursive/re-entrant execution must be prevented or
diagnosed. Writes during flush follow the deterministic scheduler policy.

---

## 7. SSR and hydration

### 7.1 Which characters are escaped?

**Decision:** Escape `&`, `<`, `>`, `"`, and `'` in text/attribute output, using context-appropriate functions.

### 7.2 How is initial state serialized?

**Decision:** Only explicitly registered serializable state is serialized using `serde_json`. The payload is emitted in:

```html
<script id="__SOLARIX_STATE__" type="application/json">...</script>
```

The script payload must be escaped safely, including closing-script sequences. Solarix does not automatically serialize every signal or arbitrary prop.

### 7.3 How are markers generated?

**Decision:** Deterministic sequential IDs in depth-first order, with marker kinds distinguishing text slots from dynamic ranges. Client and SSR must share the same marker protocol.

### 7.4 What does hydration do?

**Decision:** WASM locates the existing server-rendered nodes/anchors, then attaches effects and event listeners. It must not clone a second tree. A mismatch is reported; silent duplicate rendering is forbidden.

### 7.5 Is all SSR output hydratable?

**Decision: NO.** Only the shared supported subset is guaranteed. Browser-only, nondeterministic, or non-serializable behavior must be excluded or explicitly treated as client-only.

### 7.6 How is state associated with components?

**Decision:** The state collector uses explicit stable keys and serialization bounds. The compiler cannot infer arbitrary signal serialization. The implementation must define and test the public registration API before claiming complete hydration.

---

## 8. Consumer integration

### 8.1 How do consumers use Solarix?

**Decision:** v0.1.0 consumers declare components and props in `.rsx`, run the CLI, include generated `.rs`, and compile with Cargo. v0.2.0 adds `solarix new`/`solarix init`; the generated one-package scaffold starts the complete workflow with `cargo run`.

### 8.2 Where does generated code live?

**Decision:** `src/generated/` is the recommended location. Generated files are reproducible and must not be hand-edited. A `build.rs` integration is optional, not required.

### 8.3 What is the SSR example layout?

**Decision:** A three-crate consumer workspace:

- `ui/`: shared source/props and target-specific generated modules;
- `server/`: native Axum server and SSR HTML;
- `client/`: WASM entry point and hydration.

The example must explicitly solve the difference between client `DomNode` and native SSR output types. It must not imply that a WASM-only type can be compiled natively.

---

## 9. Version and release scope

### 9.1 Is the target version confirmed?

**Decision: YES — `0.1.0` is the released runtime baseline and `0.2.0` is the
approved development extension.** The coordinated package release is `0.2.0`
after all gates pass.

### 9.2 Which features are explicitly deferred?

**Decision:** fragments/multiple component roots, prop spreading, `rsx!` procedural macro, `if:`/`for:` directives, keyed list reconciliation, streaming SSR/Suspense, global state, CSS-in-JS, web workers/multithreading, desktop/mobile-native targets, and automatic prop generation/spreading.

### 9.3 What is required for release?

**Decision:** All acceptance criteria and quality gates in `IMPLEMENTATION_PLAN.md` must pass. README examples must compile against the actual v0.1.0 grammar. No feature may be advertised as implemented solely because it appears in a design example.

### 9.4 What does the v0.2.0 development workflow provide?

**Decision:** The application development workflow coordinates `.rsx` client
and SSR compilation, native server startup, WASM/`wasm-bindgen` asset
generation, file watching, structured diagnostics, a browser error overlay,
full reload, and root-scoped hot replacement. It also includes the native
client-side router (`ROUTER_SPEC.md`): `<Router>`, `<Route>`, `<Link>`,
`use_params()`, `use_query()`, `navigate()`, optional guards and scroll
restoration, SSR route rendering, strict hydration, and development/production
SPA fallback. `cargo run` is the only canonical scaffold entry point after
`solarix new` or `solarix init`.

### 9.5 Does v0.2.0 preserve arbitrary application state during HMR?

**Decision: NO.** Hot replacement disposes the old root and constructs a new
one. Component identity, keyed item identity, private signals, and arbitrary
props are not preserved. There is no automatic HMR state serialization in
v0.2.0.

### 9.6 What happens when a rebuild fails?

**Decision:** The last known-good generation remains active. The terminal and
development-only browser overlay receive structured diagnostics. Partial
assets are never published, and a failed generation cannot activate listeners,
effects, or a partially hydrated root.

### 9.7 How many new packages are introduced?

**Decision:** Exactly one: `cargo-solarix`. It contains the host-only CLI,
scaffold, supervisor, watcher, server, protocol, diagnostics, reload, and HMR
modules. The five existing packages are not split further.

### 9.8 How are client and SSR processes served?

**Decision:** `cargo-solarix` owns the public loopback port. The generated native
SSR application runs as a health-checked child on an internal port. The
supervisor swaps the active child after a successful build and then terminates
the old child.

### 9.9 What is the development protocol?

**Decision:** Browser events use versioned JSON with the
`solarix-dev/v1` protocol, generation IDs, asset URLs, hashes, reconnect
state, and explicit build/HMR/reload/diagnostic message types.

### 9.10 What is the HMR guarantee?

**Decision:** HMR replaces the root without a page navigation. It does not
preserve component identity, list identity, signals, memos, props, `Children`,
or arbitrary state. Client-only changes use root HMR; SSR or HTML-shell changes
use full reload. Failed HMR falls back to full reload.

### 9.11 How are generated Rust errors displayed?

**Decision:** The compiler provides a generated-Rust-to-`.rsx` source map.
Machine-readable Rust diagnostics are remapped when possible; unmapped errors
retain their generated location and are labeled accordingly. Overlay content
is rendered as text, never raw HTML.

### 9.12 Which version is released together?

**Decision:** `solarix`, `solarix-reactivity`, `solarix-dom`, `solarix-ssr`,
`solarix-compiler`, and `cargo-solarix` use synchronized
`0.2.0` versions to prevent compiler/runtime incompatibility.

### 9.13 What are the finalized operational semantics?

**Decision:** Configuration precedence is defaults, `solarix.toml`, then CLI
flags. `solarix new` requires an empty destination and `solarix init` is
idempotent without overwriting files. Native effects and native writes outside
`batch` are synchronous; WASM writes use one microtask. Root HMR performs
`dispose` and `unmount` before mounting the new generation. The generation
manifest uses SHA-256 asset hashes and the WebSocket schema is
`solarix-dev/v1`. Cleanup attempts all resources and returns the first native
failure as `ScopeDisposeError`; arbitrary WASM panic recovery is not promised.

### 9.14 Which values are accepted in dynamic slots?

**Decision:** Dynamic text and string attributes use `Display`; boolean
attributes require `bool`; typed properties use the explicit DOM mapping.
`Option`, unit and arbitrary values require an explicit user conversion.

### 9.15 How are hydration and root lifecycle states represented?

**Decision:** `mount` creates a root, `hydrate` adopts a validated root,
`dispose` releases resources without removing DOM, and `unmount` also removes
the exact root node. A successful hydration writes
`data-solarix-hydrated="solarix:v1"`; a second hydration is rejected.

### 9.16 What router behavior is included in v0.2.0?

**Decision:** The router is specified in `ROUTER_SPEC.md`. Routes match in
declaration order, parameter capture uses `use_params()`, query strings use
`use_query()`, navigation uses `<Link>`/`navigate()` with `pushState` and
`popstate`, page swaps dispose the previous page scope and mount a fresh page,
guards redirect before mounting, optional scroll restoration is opt-in, and SSR
renders only the route matching the request path. The client hydrates the
validated route range. Development and production serving apply SPA fallback
to route-like paths.

---

## 10. Final coherence rules

1. This questionnaire and `IMPLEMENTATION_PLAN.md` must be updated together whenever a normative decision changes.
2. The README is explanatory; it cannot expand the implementation scope by example.
3. Examples must use only syntax supported by the compiler.
4. A feature is considered supported only when parser, code generation, runtime, tests, and documentation agree.
5. Any ambiguity discovered during implementation must be resolved by updating this contract before coding around it.
6. No undocumented fallback behavior is permitted.
