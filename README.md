# Solarix

> **Status: pre-alpha.** Solarix is under active development. APIs, syntax, protocols, and behavior can change without notice. Do not use it in production.

**Development contract:** v0.4.0 · **Targets:** WASM client + native Rust SSR · **Edition:** Rust 2024

Solarix is a web UI library in Rust. Markup is written with the `rsx!` procedural
macro inside ordinary `.rs` files. `rsx!` expands to ordinary Rust for two
targets: a WASM client that uses the real browser DOM (`wasm-bindgen` +
`web-sys`), and a native Rust SSR buffer writer. `rustc` remains responsible for
Rust syntax, types, ownership, and borrow checking.

There is no Virtual DOM, no tree reconciliation, and no keyed list diffing.
Each component executes once per instance. Static HTML is cloned once from a
`<template>`; fine-grained signals (`create_signal`, `create_effect`,
`create_memo`) update only the exact text node, attribute, or bounded range
that changed.

```rust
use solarix::rsx;

pub fn App() -> String { // String on SSR; DomNode on wasm32
    let (count, set_count) = solarix::create_signal(0);
    rsx! {
        <main>
            <h1>Counter</h1>
            <p>{count.get()}</p>
            <button onClick={move |_| set_count.update(|n| *n += 1)}>Add</button>
        </main>
    }
}
```

## Specifications

Read in this order. MUST/MUST NOT are normative.

| Document | Responsibility |
|---|---|
| `AGENTS.md` | Rules for agents and automated contributors |
| `IMPLEMENTATION_CONTRACT_ADDENDUM.md` | Resolved contract decisions, including v0.4.0 |
| `COMPILER_SPEC.md` | `rsx!` macro, parser, diagnostics, client/SSR code generation |
| `COMPONENT_MODEL_SPEC.md` | Components, props, moves, ownership, `Children`, `SpreadProps`, context, store |
| `REACTIVITY_SPEC.md` | Signals, effects, dependencies, borrow-safe notification |
| `SCHEDULER_SPEC.md` | Queue, flush, batching, writes during flush |
| `DOM_RUNTIME_SPEC.md` | Stable node references and slot binding |
| `DYNAMIC_RANGES_AND_LISTS_SPEC.md` | Conditional/list replacement and cleanup |
| `EVENTS_SPEC.md` | Event options, propagation, cancellation, listener lifecycle |
| `SSR_HYDRATION_SPEC.md` | SSR/client equivalence, markers, hydration, mismatch recovery |
| `MEMORY_LIFECYCLE_SPEC.md` | Scope tree, resource ownership, teardown |
| `DEV_SERVER_SPEC.md` | Development server, watcher, diagnostics, reload and HMR |
| `ROUTER_SPEC.md` | Client-side router: routes, params, query, navigation, SSR/hydration, dev fallback |

The generated reader copy is `SOLARIX_ALL_SPECS.md`.

`MIGRATION_GUIDE_v0.4.0.md` explains how to move from the previous file-based
markup workflow to `rsx!` in `.rs` files.

## Packages

- `crates/solarix-reactivity` — signals, effects, memos, scheduler, context, store.
- `crates/solarix-dom` — WASM client runtime: templates, ranges, events, owner scopes, router.
- `crates/solarix-ssr` — native SSR rendering, escaping, markers, state collection, router.
- `crates/solarix-macros` — the `rsx!` procedural macro.
- `crates/solarix` — facade crate that re-exports the runtime and `rsx!`.
- `crates/cargo-solarix` — host-only tooling: `cargo solarix new`, `init`, `dev`, `build`.

## Development workflow

```sh
cargo solarix new my-app
cd my-app
cargo solarix dev --port 3000   # development server with SSR, WASM assets, watcher, HMR
cargo solarix build             # production output in target/solarix/build/
```

The scaffold uses one package and one source tree. Client and SSR sources are
derived from the same `.rs` files. A `solarix.toml` selects `[build] mode = "ssr"`
(default) or `"static"`.

CSS is not embedded by `rsx!`. Use normal assets (for example `include_str!` or
files in `public/`) and inject styles with the existing `solarix_dom::inject_styles`
API when dynamic CSS is needed. The development server serves files from
`public/` and `.css` changes still trigger a reload.

## Context and store

```rust
use solarix::{Context, createContext, createSignal, rsx, useContext};

let theme = createContext("dark".to_owned());

rsx! {
    <theme.Provider value={"light".to_owned()}>
        <Child />
    </theme.Provider>
}
```

- `createContext(default) -> Context<T>`
- `<ctx.Provider value={value}>...</ctx.Provider>` provides a value only to its
  descendants. On the client the value lives in the provider's `OwnerScope` and
  is dropped when that scope is disposed. On SSR it lives in an RAII provider
  guard while the children render.
- `useContext(&ctx) -> T` reads the nearest provided value or the default.
- `Context::provide(value, || ...)` is the manual guard form.
- `ContextProviderProps<T>` is constructed by the macro for `<ctx.Provider>`
  lowering on both client and SSR.
- `createStore(value)` is a thin alias for `create_signal(value)` returning
  `(ReadSignal<T>, WriteSignal<T>)`.

## Props and spread

- Props are typed Rust structs. Each prop expression is evaluated once, in
  source order. The macro never inserts `.clone()`.
- `{...props}` is supported only on native elements. The value must implement
  `solarix::SpreadProps`; the generated code calls `solarix::spread_props`.
  Supported value types are `bool`, `i32`, `String`, and `&'static str`;
  unsupported runtime value types fail explicitly (client throws, SSR panics)
  rather than producing an empty attribute. Spreading on a component is
  rejected with `E-SPREAD-COMPONENT`.

## Examples

- `examples/counter-client` — WASM counter.
- `examples/counter-ssr` — native SSR counter.
- `examples/form-client`, `examples/todo-client` — interactive WASM examples.
- `examples/ssr-axum` — Axum server with SSR, hydration, and router sample UI.
- `examples/form.rs`, `examples/todo-list.rs` — native snippets with `rsx!`.

## Status and limitations

- The macro reconstructs markup source from tokens; a regression test covers
  spaces between static text and slots.
- Each `rsx!` invocation has its own slot ID space. Nested component templates
  can reuse marker IDs across templates; hydration resolves markers within the
  active component/range scope and rejects duplicates inside one template.
- No Virtual DOM, fragments, keyed reconciliation, Suspense/streaming SSR,
  granular hydration, event delegation, native desktop/mobile, or `Send`/`Sync`
  guarantees.
- Browser/WASM gates need ChromeDriver. They are not run when ChromeDriver is
  absent.

## License

Apache-2.0 (see `LICENSE`).
