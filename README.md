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
