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

## Examples (`.rsx` input)

### Counter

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

### Text input with two-way binding

```rust
pub fn Input() -> DomNode {
    let (name, set_name) = create_signal(String::new());

    return (
        <div>
            <label>Name:</label>
            <input
                value={name.get()}
                onInput={move |event| set_name.set(event.target().value())}
            />
            <p>Hello, {name}</p>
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
                <div></div> // or an empty fragment when supported
            }}
        </div>
    );
}
```

> Note: attributes like `value={...}`, `disabled={...}`, `class={...}` accept any Rust expression inside `{}`. Event handlers (`onClick`, `onInput`, etc.) capture signals with `move` so they outlive the component function.

The compiler emits code that clones a `<template>`, navigates to the exact text node, wraps `{count}` in a `create_effect` and attaches the click directly to the real DOM button. The component runs exactly once; each click updates only that text node.

## Targets

- Client: `wasm32-unknown-unknown` (single-threaded; `Rc<RefCell>`, no `Arc<Mutex>`)
- Server: native Rust (Axum)
