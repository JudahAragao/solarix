# Solarix

Solarix is a web UI library in Rust that compiles **`.rsx`** directly into the **real browser DOM** (via `wasm-bindgen` + `web-sys` in WebAssembly), without Virtual DOM. Its architecture is inspired by **SolidJS**: static HTML is cloned once via `<template>` and fine-grained reactivity (`create_signal` / `create_effect`) updates only the exact node that changed.

100% semantic and SEO-friendly HTML. Works with CSS/Tailwind, screen readers and Google. SSR + natural hydration (the same `.rsx` generates HTML strings on the server via Axum; in the browser WASM only attaches effects to marked nodes).

## License

Apache-2.0 (see `LICENSE`).

## Status

Planning (pre-code). See `IMPLEMENTATION_PLAN.md` for the detailed milestone plan (M1–M4).

## Structure

```
crates/solarix-reactivity  # signals, effects, memos (~150 lines, std only)
crates/solarix-dom         # clone_template, DOM navigation, events (web-sys)
crates/solarix-compiler    # CLI solarix-c: .rsx -> .rs (client + server)
crates/solarix-ssr         # HTML string generation on the server
crates/solarix             # meta-crate (re-exports)
```

## Example (`.rsx` input)

```rust
pub fn Counter() -> DomNode {
    let (count, set_count) = create_signal(0);

    return (
        <div class="box">
            <h1>Title</h1>
            <p>Value: {count}</p>
            <button onClick={move |_| set_count.update(|n| *n += 1)}>Add</button>
        </div>
    );
}
```

The compiler emits code that clones a `<template>`, navigates to the exact text node, wraps `{count}` in a `create_effect` and attaches the click directly to the real DOM button. The component runs exactly once; each click updates only that text node.

## Targets

- Client: `wasm32-unknown-unknown` (single-threaded; `Rc<RefCell>`, no `Arc<Mutex>`)
- Server: native Rust (Axum)
