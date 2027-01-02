# Migration Guide v0.2.0 → v0.4.0

v0.4.0 replaces the `.rsx` file compiler (`solarix-c`) with the `rsx!`
procedural macro. The runtime contract from v0.1.0/v0.2.0 is unchanged.

## 1. Rename `.rsx` files to `.rs`

- `src/app.rsx` → `src/app.rs`
- Any `mod name;` module `menu.rsx` → `menu.rs` (or `menu/mod.rs`)
- Examples: `form.rsx` → `form.rs`, `todo-list.rsx` → `todo-list.rs`

## 2. Wrap markup in `rsx! { ... }`

Before (`.rsx`):

```rust
#[allow(non_snake_case)]
pub fn App() -> DomNode {
    <main><h1>Hello</h1></main>
}
```

After (`.rs`):

```rust
use solarix::rsx;

#[allow(non_snake_case)]
pub fn App() -> DomNode {
    rsx! {
        <main><h1>Hello</h1></main>
    }
}
```

Markup inside a slot expression can stay inline:

```rust
rsx! {
    <ul>
        {items.map(|item| rsx! { <li>{item}</li> })}
    </ul>
}
```

Or use direct markup inside the slot (`{if cond { <aside/> } else { <small/> }}`)
which the macro rewrites recursively.

## 3. Remove build-script compilation

The `solarix-compiler` crate and `solarix-c` binary are removed in v0.4.0.
Delete `solarix-compiler` from `[build-dependencies]` and remove the build
scripts that ran `compile`/`compile_artifact`. `rustc` expands `rsx!` directly.

Depend on the `solarix` facade (which re-exports `rsx` and `SpreadProps`) or use
`solarix-macros` directly for the macro.

## 4. Update `solarix.toml`

```toml
[app]
source = "src/app.rs"
```

## 5. Replace `css!` and `.rsx` module rules

- `css!("file.css");` is removed. Use native Rust includes or your own asset
  handling.
- `mod name;` works as ordinary Rust; `solarix dev` mirrors `.rs` modules under
  `src/generated/{client,ssr}/`.

## 6. New optional APIs

- `SpreadProps`:

```rust
use solarix::props::SpreadProps;
impl SpreadProps for MyProps {
    fn spread_into<F>(&self, mut f: F)
    where F: FnMut(&str, &dyn std::any::Any) {
        f("class", &self.class);
    }
}
// rsx! { <div {...props}></div> }
```

- Owner-scoped context:

```rust
use solarix::{createContext, useContext};
let theme = createContext(String::from("light"));
let value = theme.provide(String::from("dark"), || useContext(&theme));
```

- Store alias: `use solarix::createStore; let (read, write) = createStore(0);`

## 7. Scaffold

Run `solarix init` to regenerate a v0.4.0 scaffold with `src/app.rs` using
`rsx!`.


## Context providers in `rsx!`

Use the dotted provider tag with the context variable:

```rust
let theme = createContext("dark".to_owned());

rsx! {
    <theme.Provider value={"light".to_owned()}>
        <Child />
    </theme.Provider>
}
```

Read the value with `useContext(&theme)` during component construction. On the
client the value lives in the provider's owner scope and is dropped when the
scope is disposed. On SSR it is scoped to the children render.

## CSS

`css!` is retired. Serve styles from `public/` or embed them with
`include_str!` and call `solarix_dom::inject_styles` when runtime injection is
needed. The watcher still observes `.css` files and triggers a reload.

## Scripts and release gates

The `scripts/verify-v040-*.sh` scripts replace the v0.2.0 `.rsx` scripts:

- `verify-v040-e2e.sh` — host CLI/HTTP/WebSocket workflow.
- `verify-v040-browser-e2e.sh` — real browser mount, hydration, HMR.
- `verify-v040-production.sh` — production dependency and asset exclusion.
- `verify-v040-release.sh` — package/install/release rehearsal.
- `verify-v040-build.sh` — `solarix build` and static prerender.
- `verify-v040-router.sh` — router, SSR, hydration, navigation.
