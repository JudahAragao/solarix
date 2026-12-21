# Solarix — Implementation Plan

**Version:** 1.0 (pre-code)  
**License:** Apache-2.0 (full text in `LICENSE`)  
**Target:** WebAssembly (client) + native Rust (server)  
**Runtime:** browser (real DOM via `web-sys`), no Virtual DOM, no GPUI

---

## 1. Executive Summary

Solarix is a user-interface library for the web written in Rust. Its differentiator: it compiles **`.rsx`** files (JSX-like markup embedded in Rust) directly into instructions that manipulate the **real browser DOM** via `wasm-bindgen` + `web-sys` in WebAssembly.

The architecture follows exactly the **SolidJS** technique:

1. **At compile time**, static HTML is extracted into a `<template>` cloned **once** in the browser (`document.importNode` / `cloneNode`) — the fastest DOM operation available.
2. Each dynamic expression `{expr}` is connected **surgically** to the exact node via `create_effect`, which updates only that text node or attribute when the signal changes. The component runs **exactly once at mount time**.
3. Events (`onClick`, etc.) are attached directly to the real DOM element (`add_event_listener`).

Result: 100% semantic and SEO-friendly HTML (`<div>`, `<article>`, `<h1>`, `<button>`), works with normal CSS, Tailwind, screen readers and Google. **SSR + hydration naturally**: the same `.rsx` compiles to fast string concatenation on the server (Axum); in the browser, WASM only finds nodes marked with comments `<!--#-->` and attaches `create_effect` to them (exactly like SolidStart does). Maximum performance: the `Counter` component runs only once on mount; when state changes, only `text_node.set_text_content(...)` executes.

The previous path ("translator to GPUI") was rejected because:
- `<canvas>` without SEO, without native accessibility, without standard CSS.
- The developer is locked into GPUI runtime limitations.

---

## 2. Scope — In and Out of MVP (v0.1.0)

### In scope

| Component | Responsibility |
|-----------|----------------|
| `solarix-reactivity` | `create_signal`, `create_effect`, `create_memo`, `untracked`, `batch` (~150 lines, `Rc<RefCell>`, single-threaded) |
| `solarix-dom` | `clone_template(html)`, `first_child` / `next_sibling` navigation, `set_text_content`, `set_attribute`, `add_event_listener` |
| `solarix-compiler` | CLI `solarix-c`: reads `.rsx`, emits `.rs`. Two backends: **client** (web-sys) and **server** (HTML strings) |
| `solarix-ssr` | HTML escaping, optimized `format!()`, hydration markers `<!--#id-->` |
| `solarix` | Meta-crate re-exporting everything |
| Examples | `counter`, `todo-list`, `form`, `ssr-axum` (Axum server + WASM client) |

### Out of scope (deliberate, v0.1.0)

- Virtual DOM (any form) — this is the central architectural point.
- GPUI, egui, egui-web or any other GUI toolkit.
- Inline proc-macro `rsx!` (may come in v0.2; CLI first).
- Streaming SSR / Suspense / HTML streaming.
- Multi-threading / `Arc<Mutex>` (WASM in the browser is single-threaded by definition).
- Router, global state management, CSS-in-JS.
- Non-web targets (desktop, mobile native).

> Smaller option not taken: a proc-macro `rsx!` expanding at Rust compile time. Deferred to v0.2 because the `.rsx → .rs` CLI transpiler is simpler to implement, debug and version, and exactly meets what was specified ("transpiler .rsx -> .rs").

---

## 3. License — Apache-2.0

All code is under the full **Apache-2.0**, integral text in the `LICENSE` file.

Key points for contributors and users:
- Perpetual, worldwide, non-exclusive, royalty-free grant of copyright and patent rights (in claims necessary to contributions).
- Redistribution permitted with or without modification, provided a copy of the License accompanies, modified files carry a notice of alteration, and attribution notices (NOTICE) are preserved.
- Patents: if the user files patent litigation against Solarix, their patent license terminates.
- "AS IS", no warranties; standard liability limitations.

---

## 4. Repository Organization (Cargo Workspace)

```
solarix/
├── LICENSE                      # full Apache-2.0
├── README.md
├── IMPLEMENTATION_PLAN.md       # this document
├── Cargo.toml                   # workspace root (members only)
├── rust-toolchain.toml          # stable + wasm32-unknown-unknown target
├── .gitignore
├── crates/
│   ├── solarix/                 # meta-crate (re-exports reactivity, dom, ssr)
│   ├── solarix-reactivity/      # signals, effects, memos (~150 lines, std only)
│   ├── solarix-dom/             # clone_template, DOM navigation, events (wasm-bindgen/web-sys)
│   ├── solarix-compiler/        # transpiler .rsx -> .rs (CLI solarix-c)
│   ├── solarix-ssr/             # server-side HTML string generation
│   └── solarix-macro/           # (v0.2, optional) proc-macro rsx!
├── examples/
│   ├── counter/
│   ├── todo-list/
│   ├── form/
│   └── ssr-axum/                # Axum server serving HTML + WASM client
└── tests/                       # integration tests / compiler snapshots
```

Responsibilities by crate:

- **`solarix-reactivity`**: zero dependencies (`std` only). Fine-grained reactivity, single-threaded.
- **`solarix-dom`**: `wasm-bindgen` + `web-sys`. Minimal `web-sys` surface (`document`, `element`, `node`, `text`, `html_element`, `event_target`).
- **`solarix-compiler`**: `clap` for CLI; lightweight `.rsx` parser (manual initially, or `nom`/`pest` decided in M2 — start manual to avoid heavy dependency).
- **`solarix-ssr`**: `serde`/`serde_json` for initial-state serialization (hydration).
- **`solarix`**: public re-exports; no new logic.

---

## 5. Pillar 1 — Reactive System (`solarix-reactivity`)

### Principle

Single-threaded (WASM in the browser is single-threaded) → `Rc<RefCell<...>>`, no `Arc<Mutex>`, no `Send`/`Sync` or exotic lifetime problems. A `thread_local!` holds the "current effect" during execution, enabling automatic dependency tracking (SolidJS style).

### Public API

```rust
pub fn create_signal<T>(value: T) -> (ReadSignal<T>, WriteSignal<T>)
pub fn create_effect<F>(f: F) where F: FnMut()
pub fn create_memo<T, F>(f: F) -> Memo<T> where T: PartialEq + Clone
pub fn untracked<F, R>(f: F) -> R
pub fn batch<F, R>(f: F) -> R

pub struct ReadSignal<T> { get(&self) -> T where T: Clone }
pub struct WriteSignal<T> {
    pub fn set(&self, value: T) where T: Clone
    pub fn update<F>(&self, f: F) where F: FnOnce(&mut T)
}
pub struct Memo<T> { value(&self) -> T where T: Clone }
```

### Semantics (~150 lines)

- `create_signal`: creates `Rc<SignalInner<T>>` where `SignalInner { value: RefCell<T>, subscribers: RefCell<Vec<Weak<RefCell<Effect>>>> }`. `Weak` avoids reference cycles between signal and effects.
- Reading the signal inside a `create_effect` registers that effect as a subscriber (**tracking**).
- Writing to the signal marks subscribed effects as "dirty" and schedules re-execution in a **microtask** (automatic batching), avoiding duplicate re-runs in the same tick.
- `create_effect` runs the function immediately, cleans old dependencies, tracks new ones, and keeps a `dispose` to unsubscribe from old signals.
- `create_memo` is an effect with a cached value: notifies dependents only if the value changed (`PartialEq`).
- `untracked` executes without tracking dependencies. `batch` delays notifications until the block ends.

### M1 Acceptance Criterion

A counter (signal + effect writing to DOM) reacts to clicks with exactly one text-node update per click, without re-running the component function.

---

## 6. Pillar 2 — `.rsx` Compiler (`solarix-compiler`)

### Input example (`App.rsx`)

```rust
pub fn Counter() -> DomNode {
    let (count, set_count) = create_signal(0);

    <div class="box">
        <h1>Fixed Title</h1>
        <p>Value: {count}</p>
        <button onClick={move |_| set_count.update(|n| *n += 1)}>
            Add
        </button>
    </div>
}
```

### Generated client output (`.rs`)

```rust
pub fn Counter() -> DomNode {
    let (count, set_count) = create_signal(0);

    // 1. Static structure via native browser <template> (single clone, ultra fast)
    let root = clone_template(r#"<div class="box"><h1>Fixed Title</h1><p>Value: <!></p><button>Add</button></div>"#);

    // 2. Navigate to exact nodes (firstChild / nextSibling)
    let p_node = root.first_child().unwrap().next_sibling().unwrap();
    let text_node = p_node.first_child().unwrap().next_sibling().unwrap(); // the <!> node
    let btn_node = p_node.next_sibling().unwrap();

    // 3. Surgical reactivity: only this text_node is updated
    create_effect(move || {
        text_node.set_text_content(Some(&count.get().to_string()));
    });

    // 4. Event attached directly to the real DOM element
    add_event_listener(&btn_node, "click", move |_| set_count.update(|n| *n += 1));

    root
}
```

### Compiler phases

1. **Parse** the `.rsx`: separate static markup chunks from Rust expressions inside `{}` and dynamic attributes `on*={...}` / `attr={...}`.
2. **Static/dynamic separation**: fixed HTML becomes the `<template>` string. Each `{expr}` becomes a placeholder position (`<!>`) with a sequential, stable ID.
3. **Navigation path computation**: from `root`, the compiler emits the sequence of `first_child()` / `next_sibling()` that reaches each dynamic node, in template appearance order.
4. **Client codegen**: emits `clone_template`, node navigation, one `create_effect` per dynamic expression (text or attribute via `set_attribute`) and one `add_event_listener` per `on*` attribute.
5. **Server codegen (SSR)**: same reading, emits optimized `format!()` with HTML escaping and hydration markers `<!--#id-->` at dynamic points.

### Control flow in MVP (v0.1.0)

- `{expr}` in element text and attributes.
- `on*` for events.
- Simple loops via Rust iteration (`items.iter().map(...)` generating nodes).
- Conditionals via Rust ternary expression inside `{}`.

> Anything beyond that (Solid-style `if:` / `for:` directives) is deferred to v0.2. Keep the compiler small and predictable.

---

## 7. Pillar 3 — SSR + Hydration (`solarix-ssr`)

### Server (Axum)

The same `.rsx` compiles in **SSR** mode and emits pure HTML:

```html
<div class="box">
  <h1>Fixed Title</h1>
  <p>Value: <!--#0--></p>
  <button>Add</button>
</div>
<script id="__SOLARIX_STATE__">{"count":0}</script>
```

IDs (`#0`, `#1`, …) are **deterministic**, generated by the compiler from the node position in the template — identical on server and client.

### Browser (hydration)

WASM does **not** re-clone the template from scratch. It:
1. Receives HTML already mounted by the server.
2. Finds nodes by markers `<!--#id-->` in the existing DOM.
3. Attaches `create_effect` to these nodes and reconnects events.

Result: immediate interactivity without duplicating HTML, exactly like SolidStart. In development, the compiler emits a warning if client marker count doesn't match server count (hydration mismatch).

---

## 8. Milestone Schedule

| Milestone | Deadline | Deliverables | Acceptance criterion |
|-----------|----------|--------------|----------------------|
| **M1 — Reactive core + DOM** | Weeks 1–2 | `solarix-reactivity`, `solarix-dom`; unit tests (signals, effects, memos, batch, untracked) | Reactive counter works in headless browser (`wasm-bindgen-test`); one click = one text-node update |
| **M2 — `.rsx` compiler** | Weeks 3–5 | `solarix-compiler` CLI (`.rsx → .rs`), client and server backends | Transpiles the counter example; client output mounts DOM identical to input; server output generates HTML with markers |
| **M3 — Hydration + SSR** | Weeks 6–7 | `solarix-ssr`; `ssr-axum` example (server + WASM client) | Page served by Axum hydrates on client; clicking the button works without remounting DOM |
| **M4 — Examples, docs, release** | Week 8 | Examples `counter`, `todo-list`, `form`; README; clippy/fmt; tag `v0.1.0` | `cargo test --all-targets` green; `cargo clippy --all-targets` clean; `cargo fmt --check` OK |

**Total estimated:** ~8 weeks.

---

## 9. Dependency Stack

| Crate | Use |
|-------|-----|
| `wasm-bindgen`, `web-sys` | Official browser bindings (client) |
| `clap` | CLI of the `solarix-c` transpiler |
| `serde`, `serde_json` | Initial state for hydration (SSR) |
| `wasm-bindgen-test` | Headless browser tests |
| `axum` | SSR server example (example only) |
| `clippy`, `rustfmt` | Code quality |

In `web-sys`, enable **only** the required DOM features (`Element`, `Node`, `Text`, `HtmlElement`, `EventTarget`, `Document`, `Window`) to control WASM size.

---

## 10. Testing Strategy

1. **Unit (reactivity):** `create_signal` notifies effects; `create_memo` notifies only when value changes; `batch` groups notifications; `untracked` doesn't track; dispose removes subscription (no `Rc` leak).
2. **Compiler snapshots:** `.rsx` input → expected `.rs` output (tree string comparison).
3. **E2E (DOM):** mount counter in browser, click button, verify `text_content` of the exact node; verify the component function did not run again.
4. **SSR/hydration:** generated HTML contains markers `<!--#id-->`; hydration finds nodes without creating duplicates; marker-count mismatch emits a warning in console (dev mode).
5. **CI:** `cargo test --all-targets`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `wasm-pack test --headless` (when WASM target is configured).

---

## 11. Risks and Mitigations

| Risk | Mitigation |
|------|------------|
| WASM is single-threaded; `Rc<RefCell>` is not `Send`/`Sync` | Document Solarix as **web-only** (`wasm32-unknown-unknown`). Never force `Send`/`Sync`. If workers are ever needed, migrate to `Arc<Mutex>` at that specific point. |
| `first_child`/`nextSibling` navigation breaks if template changes | The path is generated by the compiler from the static template of the own `.rsx`. Static contract compiler ↔ runtime; any `.rsx` change recompiles and regenerates the path. |
| SSR vs client mismatch (broken hydration) | Deterministic, stable IDs; marker-count validation in dev-mode; explicit console warning on mismatch. |
| WASM binary size | `web-sys` with minimal features; `wasm-opt` in release. |
| Complex Rust expressions inside `{}` | Compiler emits `{expr}` as an opaque block inside the `create_effect` closure. Regular Rust limitations apply; document in README. |

---

## 12. v0.1.0 Delivery Checklist

- [ ] `LICENSE` (full Apache-2.0) + `README.md`
- [ ] Cargo workspace with 5 crates compiling independently
- [ ] `solarix-reactivity`: signal, effect, memo, untracked, batch + tests
- [ ] `solarix-dom`: `clone_template`, navigation, attributes, events
- [ ] `solarix-compiler`: CLI transpiles `.rsx → .rs` (client + server)
- [ ] Example `counter` running on client WASM
- [ ] Example `ssr-axum`: server emits HTML, client hydrates, button works
- [ ] `cargo test --all-targets` green
- [ ] `cargo clippy --all-targets -- -D warnings` clean
- [ ] `cargo fmt --check` clean
- [ ] Tag `v0.1.0` in repository

---

## 13. Immediate Next Steps

1. Create `LICENSE`, `README.md`, `Cargo.toml` (workspace) and crate manifests (this plan).
2. Write `solarix-reactivity` (~150 lines) and its tests.
3. Write `solarix-dom` (`clone_template` + helpers).
4. Implement `solarix-compiler` v0.1 (client backend first).

---

## Appendix A — Complete Example: Counter

**Input (`counter.rsx`):**

```rust
pub fn Counter() -> DomNode {
    let (count, set_count) = create_signal(0);

    <div class="box">
        <h1>Counter</h1>
        <p>Value: {count}</p>
        <button onClick={move |_| set_count.update(|n| *n += 1)}>Add</button>
    </div>
}
```

**What happens in production:**
1. Server generates HTML with `<!--#0-->` in place of `{count}`.
2. Browser receives the HTML, clones the template once, finds the text node of marker `#0`, attaches a `create_effect` that calls `set_text_content` only there when `count` changes.
3. The button click calls `set_count.update(...)`; the effect runs; the browser repaints only that text. Component executed exactly once.

---

## Appendix B — Reactive System Skeleton (~150 lines)

```rust
use std::cell::{RefCell, RefMut};
use std::rc::{Rc, Weak};

thread_local! {
    static CURRENT_EFFECT: RefCell<Option<Weak<RefCell<Effect>>>> = RefCell::new(None);
}

struct Effect {
    run: RefCell<Box<dyn FnMut()>>,
    deps: RefCell<Vec<Weak<RefCell<SignalAny>>>>,
    dirty: RefCell<bool>,
}

struct SignalInner<T> {
    value: RefCell<T>,
    subscribers: RefCell<Vec<Weak<RefCell<Effect>>>>,
}

pub struct Signal<T> { inner: Rc<SignalInner<T>> }
pub struct ReadSignal<T> { signal: Signal<T> }
pub struct WriteSignal<T> { signal: Signal<T> }

pub fn create_signal<T>(value: T) -> (ReadSignal<T>, WriteSignal<T>) {
    let inner = Rc::new(SignalInner {
        value: RefCell::new(value),
        subscribers: RefCell::new(Vec::new()),
    });
    (
        ReadSignal { signal: Signal { inner: inner.clone() } },
        WriteSignal { signal: Signal { inner } },
    )
}

impl<T> ReadSignal<T> {
    pub fn get(&self) -> T where T: Clone {
        CURRENT_EFFECT.with(|slot| {
            if let Some(eff) = slot.borrow().as_ref().and_then(|w| w.upgrade()) {
                self.signal.inner.subscribers.borrow_mut().push(Rc::downgrade(&eff));
            }
        });
        self.signal.inner.value.borrow().clone()
    }
}

impl<T> WriteSignal<T> {
    pub fn set(&self, value: T) where T: Clone {
        *self.signal.inner.value.borrow_mut() = value;
        Self::notify(&self.signal);
    }
    pub fn update<F>(&self, f: F) where F: FnOnce(&mut T) {
        f(&mut *self.signal.inner.value.borrow_mut());
        Self::notify(&self.signal);
    }
    fn notify(signal: &Signal<T>) {
        let subs: Vec<_> = signal.inner.subscribers.borrow().iter()
            .filter_map(|w| w.upgrade()).collect();
        for eff in subs { *eff.dirty.borrow_mut() = true; }
        schedule_flush();
    }
}

pub fn create_effect<F>(f: F) where F: FnMut() {
    let effect = Rc::new(RefCell::new(Effect {
        run: RefCell::new(Box::new(f)),
        deps: RefCell::new(Vec::new()),
        dirty: RefCell::new(false),
    }));
    run_effect(&effect);
    CURRENT_EFFECT.with(|slot| *slot.borrow_mut() = Some(Rc::downgrade(&effect)));
}

fn run_effect<T>(effect: &Rc<RefCell<Effect>>) {
    // clear old deps, run fn with CURRENT_EFFECT set, re-attach subscribers
    // (impl ~30 lines: swap deps, execute, re-raise subscribers)
}

pub fn create_memo<T, F>(f: F) -> Memo<T> where T: PartialEq + Clone {
    // effect with cache; notifies dependents only if value changed
    unimplemented!()
}
pub fn untracked<F, R>(f: F) -> R { /* CURRENT_EFFECT = None during f */ unimplemented!() }
pub fn batch<F, R>(f: F) -> R { /* delays flush until end of block */ unimplemented!() }
pub struct Memo<T> { /* ... */ }

fn schedule_flush() { /* microtask via wasm-bindgen / queue_microtask */ }
```

> This skeleton is intentionally empty and is not final production code; it serves as the contract for M1. The real implementation fills `run_effect`, `schedule_flush` (browser microtask) and `dispose` handling.
