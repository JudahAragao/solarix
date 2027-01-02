> Historical planning document. The v0.3.0 contract replaces `.rsx` files and `solarix-c` with the `rsx!` macro in `.rs` files. See `MIGRATION_GUIDE_v0.3.0.md` and `AGENTS.md` for the current rules.

# Solarix — Implementation Plan

**Version:** `0.1.0` runtime baseline / `0.2.0` development extension
**Status:** Historical v0.1.0 implementation plan; current normative decisions are in `AGENTS.md`, `IMPLEMENTATION_CONTRACT_ADDENDUM.md`, and subsystem specifications.
**License:** Apache-2.0  
**Targets:** WebAssembly client (`wasm32-unknown-unknown`) and native Rust SSR  
**Edition:** Rust 2024

> This plan is subordinate to `AGENTS.md`, `IMPLEMENTATION_CONTRACT_ADDENDUM.md`
> and the affected subsystem specification. `SOLARIX_ALL_SPECS.md` is generated
> from those sources and is not an independent authority.

---

## 1. Product definition

Solarix is a web UI library written in Rust. It introduces `.rsx`, a source format that combines ordinary Rust code with JSX-like HTML markup. The Solarix compiler transpiles `.rsx` into ordinary `.rs` source code. The generated Rust is then compiled by the normal Rust toolchain.

Solarix renders semantic HTML into the browser's **real DOM** using `wasm-bindgen` and `web-sys`. It does not use a Virtual DOM and does not diff complete UI trees.

The v0.1.0 architecture has four defining properties:

1. **Compile-time static extraction:** static markup is emitted as an HTML template and cloned once for a client-side component instance.
2. **Fine-grained updates:** dynamic text and supported dynamic attributes are connected to reactive effects that update only their target DOM node or property.
3. **Ordinary Rust components and props:** component functions receive normal, statically typed Rust values. Props are not a runtime object, a JavaScript object, or a framework-specific dynamic map.
4. **One source, two outputs:** the same supported `.rsx` source can be compiled for client DOM output or server HTML output. SSR/hydration is supported only for the explicitly defined v0.1.0 subset.

The library is inspired by SolidJS's fine-grained reactivity and static DOM strategy. This is an architectural inspiration, not a claim of API or implementation compatibility with SolidJS.

## 2. Terminology and invariants

- **`.rsx` source:** a file containing Rust items and Solarix markup expressions.
- **Markup expression:** an HTML-like element tree appearing in a Rust expression position.
- **Component:** a normal Rust function whose body may return a markup expression and whose return type is `DomNode` for client output or the SSR node/output type for server output as defined by the generated target.
- **Props:** the ordinary Rust function parameter(s) supplied by the caller. In v0.1.0, the recommended and supported component convention is one named props struct passed by value.
- **Dynamic slot:** a Rust expression inside markup, such as `{props.label}`.
- **Dynamic attribute:** an attribute whose value is a Rust expression, such as `disabled={props.loading}`.
- **Event attribute:** an `on...={closure}` attribute compiled to a direct DOM event listener.
- **Static template:** the static HTML structure emitted by the compiler for one component.
- **Hydration marker:** a deterministic HTML comment identifying a dynamic SSR location.
- **Component instance:** one execution of a component function and its resulting DOM nodes/effects/listeners.

The following invariants are mandatory:

- A component function executes once when that component instance is created or hydrated. Reactive updates must not rerun the component function.
- A signal read in a dynamic slot or dynamic attribute is tracked by the effect generated for that slot.
- Static nodes are not recreated during ordinary signal updates.
- Event handlers are attached directly to their target DOM elements.
- The compiler must preserve Rust expression semantics; it must not parse or rewrite the interior of a Rust expression beyond locating its balanced closing brace.
- Generated code must be deterministic for identical source, compiler version, and options.
- Unsupported constructs produce actionable compile-time diagnostics.
- No generated code may depend on a Virtual DOM.

## 3. Version 0.1.0 scope

### 3.1 Included

| Area | v0.1.0 contract |
|---|---|
| `.rsx` compiler | CLI transpiler from `.rsx` to `.rs`; `client` and `ssr` targets |
| Rust integration | Rust items, functions, structs, enums, imports, and ordinary Rust expressions outside markup are preserved |
| Elements | Standard lowercase HTML element names; nested elements; self-closing HTML elements |
| Static attributes | Quoted string, boolean, and supported literal attributes |
| Dynamic attributes | `name={rust_expr}` for the explicitly supported attribute categories |
| Text expressions | `{rust_expr}` inside element content |
| Components and props | JSX-like custom component elements and typed Rust props structs; generated calls remain ordinary Rust |
| Reactivity | signals, effects, memos, `untracked`, `batch`, explicit effect disposal |
| DOM | template cloning, node navigation, text updates, attribute/property updates, event listener registration and cleanup |
| Lists | Rust iterator expressions in dynamic slots, subject to the dynamic-node contract in §7.5 |
| Conditionals | Rust `if` expressions in dynamic slots, subject to the dynamic-node contract in §7.6 |
| SSR | escaped HTML string generation for the supported markup subset |
| Hydration | marker-based attachment to compatible existing DOM; no template replacement |
| Examples | counter, todo list, form, and Axum SSR/hydration vertical slice |
| Quality | unit, snapshot, browser, SSR/hydration, formatting, lint, and CI checks |

### 3.2 Excluded

The following are explicitly not part of v0.1.0:

- Virtual DOM, tree diffing, or a reconciliation runtime.
- GPUI, egui, desktop-native, or mobile-native rendering.
- Inline procedural macro `rsx!`.
- Custom component prop spreading and implicit prop forwarding. JSX-like custom component tags are included in v0.1.0.
- Multiple root nodes/fragments as a component return value. A component has exactly one root element.
- `if:` and `for:` directives.
- Streaming SSR, Suspense, async rendering, and server components.
- Global state manager, CSS-in-JS, and built-in styling system.
- Web Workers and multi-threaded reactive execution.
- Automatic keyed reconciliation for dynamic lists.
- Automatic form-control two-way binding. Input events and state updates are explicit Rust event handlers.
- Automatic prop generation, runtime prop maps, implicit prop spreading, and JavaScript-style destructuring.
- Automatic hydration recovery or silent fallback when server/client structures differ.
- A general-purpose HTML parser or support for arbitrary browser DOM mutation as a reactive source.

## 4. Workspace and crate architecture

### 4.1 Repository layout

```text
solarix/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── LICENSE
├── README.md
├── IMPLEMENTATION_PLAN.md
├── IMPLEMENTATION_QUESTIONNAIRE.md
├── crates/
│   ├── solarix/
│   ├── solarix-reactivity/
│   ├── solarix-dom/
│   ├── solarix-compiler/
│   └── solarix-ssr/
├── examples/
│   ├── counter-client/
│   ├── counter-ssr/
│   ├── todo-client/
│   ├── form-client/
│   └── ssr-axum/
└── crates/*/tests/
```

All five published crates must have version `0.1.0`, edition `2024`, and Apache-2.0 licensing. The workspace root is not itself a published crate.

### 4.2 Crate responsibilities

**`solarix-reactivity`**
- Platform-independent reactive primitives.
- `std` only in the core implementation.
- Single-threaded `Rc`/`Weak`/`RefCell` model.
- No dependency on `web-sys` or DOM types.
- Platform scheduling adapter enabled only for the WASM target.

**`solarix-dom`**
- Browser-only DOM wrapper and operations.
- `DomNode`, template cloning, navigation, text/attribute/property mutation, event listeners.
- Listener and mount cleanup handles.
- No parser or compiler logic.

**`solarix-compiler`**
- `.rsx` lexer/scanner, parser, validation, and Rust code generation.
- CLI binary named `solarix-c`.
- No browser runtime dependency.
- Emits ordinary Rust source and diagnostics.

**`solarix-ssr`**
- Native HTML escaping and server-side rendering helpers.
- Safe JSON script payload serialization helpers.
- No browser APIs.

**`solarix`**
- Facade/meta-crate.
- Re-exports public modules and a `prelude`.
- Does not duplicate runtime implementations.

### 4.3 Dependency direction

```text
consumer application
   ├── solarix (facade)
   ├── generated .rs
   └── solarix-c (build/dev tool)
          └── solarix-compiler

solarix (facade)
   ├── solarix-reactivity
   ├── solarix-dom       [WASM target]
   └── solarix-ssr       [native target]
```

`solarix-reactivity` must not depend on `solarix-dom`. The compiler emits fully qualified paths and must not require wildcard imports in consumer code.

## 5. Public component and props contract

### 5.1 JSX-like custom component elements are supported in v0.1.0

Custom components are first-class markup elements. Their call-site syntax must be JSX-like; users must not need to call component functions manually inside `{...}`.

Source:

```rust
pub struct ButtonProps {
    pub label: String,
    pub primary: bool,
    pub disabled: bool,
}

pub fn Button(props: ButtonProps) -> DomNode {
    <button
        class={if props.primary { "btn-primary" } else { "btn-secondary" }}
        disabled={props.disabled}
    >
        {props.label}
    </button>
}

pub fn Toolbar(props: ToolbarProps) -> DomNode {
    <div class="toolbar">
        <Button
            label={"Salvar".to_string()}
            disabled={props.disabled}
            primary={props.primary}
        />
    </div>
}
```

The compiler transforms a custom element into an ordinary Rust component call and a props struct literal. Conceptually:

```rust
Button(ButtonProps {
    label: "Salvar".to_string(),
    disabled: props.disabled,
    primary: props.primary,
})
```

This is generated output, not the syntax users are expected to write.

### 5.2 Component and props naming convention

For v0.1.0, a custom component tag resolves using a deterministic convention:

- `<Button ... />` resolves to the Rust function `Button` and the props type `ButtonProps` in the same lexical/module scope.
- `<ui::Button ... />` resolves to `ui::Button` and `ui::ButtonProps`.
- The component identifier must begin with an uppercase Unicode/Rust identifier character; lowercase standard HTML tags are native elements.
- The compiler does not generate the component function or props struct.
- The function must accept exactly one parameter of the matching props type. Its return type must be the active target's component node type.
- Rust name resolution and `rustc` remain authoritative for visibility, imports, type compatibility, and ownership.

No runtime component registry is required. The compiler emits a normal Rust path call. A custom component tag that cannot be resolved by this convention is a compile error with a source location.

### 5.3 Attribute-to-prop mapping

Each custom component attribute maps directly to a field in its `Props` struct:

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

Rules:

1. Custom component attributes must use valid Rust field identifiers. Their names are not HTML-normalized or automatically renamed.
2. Attribute values must be Rust expressions in braces (`field={expr}`), or supported literal shorthand as defined below. The recommended and unambiguous form is always `{expr}`.
3. Duplicate props are compile-time errors.
4. The compiler does not invent defaults. Missing required fields and unknown fields are rejected by generated Rust type checking; the compiler should additionally diagnose them when it has enough information.
5. Prop spreading (`{..props}`), implicit forwarding, and JavaScript-style destructuring are not supported in v0.1.0.
6. `key` has no special reconciliation meaning in v0.1.0. It is an ordinary prop only if the props struct declares it.
7. Event-looking names on a custom component, such as `on_click`, are ordinary Rust props. They are not automatically attached as DOM listeners by the caller. The child component decides how to use them.

### 5.4 Children contract

JSX-style children are supported. When a custom component has children, the compiler supplies them through a reserved `children` field in the component's props struct:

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

pub fn Toolbar(props: ToolbarProps) -> DomNode {
    <div>
        <Button disabled={props.disabled} primary={props.primary}>
            {props.label}
        </Button>
    </div>
}
```

The compiler conceptually generates a `ButtonProps` literal whose `children` field is a `Children` value containing the compiled child content. `Children` is a Solarix target-aware public type re-exported from the facade: its client representation owns one or more DOM nodes; its SSR representation owns already-rendered, safely composed child output. This is a rendering payload abstraction, not a Virtual DOM and is never diffed.

Children rules:

- A component with child content must declare `pub children: solarix::Children` (or the equivalent imported public type) in its props struct.
- A component without child content does not receive an implicit `children` field; its props struct need not declare one.
- Supplying children to a component whose props struct has no `children` field is an error.
- Text, dynamic text expressions, native elements, and nested custom components may appear as children.
- Adjacent text nodes may be coalesced, but child order is preserved.
- `Children` can be rendered with `{props.children}` in the component body.
- Children are not automatically cloned or replayed. Ownership follows normal
  Rust rules; repeated output requires explicitly constructing independent
  `Children` payloads.

### 5.5 Native elements versus custom components

- Lowercase tags (`div`, `button`, `input`, `svg`, etc.) compile to DOM/SSR elements.
- Uppercase tags (`Button`, `Card`) and qualified uppercase paths (`ui::Button`) compile to component calls.
- A lowercase custom component name is not supported in v0.1.0 because it is ambiguous with HTML.
- Native element attributes follow HTML/DOM attribute rules. Custom component attributes follow Rust props-field rules. These are separate validation paths.

### 5.6 Component return type and target model

Client components return `solarix_dom::DomNode`. Native SSR components return the SSR target's node/output type. `solarix::Children` and the facade's target-specific aliases must resolve to the correct target representation under conditional compilation. The implementation must provide a compiling example proving the shared component/props strategy; it must not pretend the WASM-only `DomNode` is available on native targets.

### 5.7 Lifecycle and ownership

- A component function executes once per component instance.
- A component invoked from a custom tag is an ordinary Rust call emitted by the compiler.
- Effects and DOM listeners created during component construction must be owned by the relevant component/mount cleanup scope.
- Child component cleanup must be associated with its parent subtree so unmounting a parent disposes descendant effects and listeners.
- If automatic ownership scopes cannot be completed for v0.1.0, the implementation must define an explicit cleanup API and must not claim automatic recursive cleanup.


## 6. `.rsx` source language contract

### 6.1 File model

A `.rsx` file is Rust source with markup expressions. Rust declarations and statements remain Rust. A markup element tree is accepted where a Rust expression is expected.

The compiler must not treat all angle-bracket sequences as markup. Markup parsing is entered only in a recognized expression position and when the token sequence begins a valid lowercase HTML element according to the grammar. Rust generic syntax must not be misclassified.

### 6.2 Elements and custom component tags

Supported forms:

```rust
<div></div>
<div />
<input />
<div><span>Text</span></div>
```

Rules:
- Standard lowercase HTML tags are treated as DOM elements.
- Tag names are case-sensitive.
- Opening and closing names must match exactly.
- Void HTML elements may be self-closing or use the accepted void-element syntax; they must not contain children.
- Uppercase component tags and qualified uppercase component paths are parsed as custom components and resolved using the `Component` / `ComponentProps` convention in §5.
- Exactly one root element is required for a component's markup return expression.

### 6.3 Attributes

For lowercase native HTML elements, attributes follow the DOM rules below. For uppercase custom component tags, attributes are Rust props fields and follow §5.3; the compiler must not apply HTML boolean-attribute or name-normalization rules to component props.

Static attributes:

```rust
<div class="panel" title="Account" />
<button disabled />
```

Dynamic attributes:

```rust
<input value={name.get()} />
<button disabled={props.disabled} />
<div class={if active { "active" } else { "idle" }} />
```

Contract:
- Attribute names are preserved as written, except where a documented DOM property mapping is required.
- Quoted static values are HTML-escaped by the relevant backend.
- Boolean HTML attributes use presence/absence semantics.
- Dynamic values must have a supported, unambiguous conversion. `bool` is supported for boolean attributes; string-like values are supported for string attributes. Other types require explicit conversion in the Rust expression.
- Event attributes are recognized by the `on` prefix followed by a non-empty event name, e.g. `onClick`, `onInput`.
- Event handlers must be Rust closures compatible with the runtime listener signature.
- Duplicate attributes are compile-time errors.
- Spread attributes are not supported.

### 6.4 Text and expression slots

```rust
<p>Hello</p>
<p>Hello, {props.name}</p>
<p>{count.get()}</p>
```

- `{...}` contains a Rust expression, not a Solarix-specific expression language.
- Braces are balanced with awareness of Rust strings, raw strings, character literals, comments, and nested delimiters.
- A dynamic text expression must be convertible to display text using the documented `Display`-based contract or an explicit `.to_string()`.
- The compiler emits a dedicated text node/marker for each dynamic text slot.
- Adjacent static text may be coalesced; dynamic slots must remain distinct.

### 6.5 Rust expression scanner

The scanner must correctly handle:
- nested `{}`, `()`, and `[]`;
- normal and raw string literals;
- escaped quotes and backslashes;
- character literals and lifetimes;
- line and block comments, including nested block comments;
- closures and `move` closures;
- generic expressions containing `>`;
- `if/else`, `match`, and method chains.

The scanner's responsibility is to find the matching expression boundary. Rust syntax/type correctness remains the responsibility of `rustc`, except for Solarix-specific structural validation.

### 6.6 Loops and lists

Rust iteration is allowed inside a dynamic slot:

```rust
<ul>
    {props.items.iter().map(|item| {
        <li>{item}</li>
    })}
</ul>
```

The v0.1.0 contract is intentionally limited:
- The expression must produce the documented iterable of `DomNode` values or the supported display-node collection type.
- The compiler/runtime inserts the resulting nodes into a dynamic container/anchor range.
- Each update replaces the contents of that dynamic range; it does not perform keyed reconciliation.
- Stable identity, keyed diffing, incremental list updates, and preservation of per-item local state are not guaranteed.
- The iterator expression is evaluated when its owning effect reruns. It must read reactive dependencies to rerun.
- SSR renders the current collection in order and emits hydration markers for the dynamic range.

### 6.7 Conditional rendering

Rust `if/else` expressions are allowed inside a dynamic slot:

```rust
<div>
    {if props.show {
        <p>{props.message}</p>
    } else {
        <p>Nothing to show</p>
    }}
</div>
```

- Both branches must resolve to the same supported node representation.
- The condition is reactive only if it reads a signal/memo while the generated effect is active.
- On change, the dynamic range is replaced; no Virtual DOM diff is performed.
- A branch may return one element or a supported node collection only if that return shape is explicitly accepted by the compiler type contract.
- Empty fragments are not supported in v0.1.0; use an explicit empty element or a documented empty dynamic range.

### 6.8 Unsupported syntax diagnostics

The compiler must reject, with source location and actionable message:
- custom component tags that violate the component/props naming convention;
- fragments/multiple roots;
- `if:`/`for:` directives;
- spread attributes;
- malformed or mismatched tags;
- unsupported dynamic attribute types;
- unsupported expression result types;
- malformed event handlers;
- invalid void-element children.

## 7. Compiler architecture and CLI

### 7.1 CLI

Canonical command:

```bash
solarix-c --target client input.rsx -o src/generated/input.rs
solarix-c --target ssr input.rsx -o src/generated/input_ssr.rs
```

Required options:
- `--target <client|ssr>` (required);
- input `.rsx` path (required);
- `-o, --output <path>` (required for v0.1.0);
- `--check` may validate without writing output if implemented, but is not required.

Unknown targets, missing files, invalid UTF-8, and write failures must return non-zero exit codes with diagnostics.

### 7.2 Pipeline

1. Read source and preserve source spans.
2. Lex Rust-aware delimiters and identify markup expression boundaries.
3. Parse markup into a small internal AST.
4. Validate tags, attributes, expression positions, roots, and supported constructs.
5. Build deterministic node/slot metadata.
6. Generate client or SSR Rust.
7. Write output atomically where practical.
8. Return diagnostics with file, line, column, and source excerpt.

### 7.3 Parser strategy

Use a hand-written recursive-descent parser for the markup grammar and a dedicated Rust-aware brace scanner for embedded expressions. Do not use regular expressions as the primary parser.

The compiler may use a small tokenization dependency if justified, but the v0.1.0 baseline should avoid parsing arbitrary Rust ASTs. Rust expressions are preserved as source slices and validated by `rustc`.

### 7.4 Determinism

- Slot IDs are assigned in depth-first source order.
- IDs start at `0` for each component output.
- The same source and compiler version produce the same IDs and generated code.
- Client and SSR backends must share the same slot traversal algorithm.
- IDs are not global across the page; hydration lookup is scoped to the component/root instance or uses an explicitly collision-safe scheme.

### 7.5 Client code generation

Client output must:
1. Build a static HTML template for the static portions of the component.
2. Clone the template once per component instance.
3. Resolve target nodes using generated navigation paths or a stable internal marker strategy.
4. Create effects for dynamic text and dynamic attributes.
5. Attach event listeners directly to their elements.
6. Retain effect/listener handles for component cleanup.

Generated code must not re-run the component function on signal changes.

### 7.6 SSR code generation

SSR output must:
1. Build HTML using `String::with_capacity` and `push_str`.
2. Escape all untrusted text and attribute values.
3. Emit deterministic markers around dynamic ranges/slots.
4. Serialize only explicitly registered initial state.
5. Avoid serializing arbitrary component props or closures automatically.
6. Generate valid HTML for the supported subset.

The precise state-registration API must be explicit. The compiler must not assume it can discover all signals or serialize arbitrary `T`. A signal is serialized only when the application explicitly supplies it to the SSR state collector through the public API.

## 8. Reactive runtime (`solarix-reactivity`)

### 8.1 Public API

The following API is normative, with bounds shown:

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

If the implementation exposes `Memo::value()` as an alias, it must also expose/document `get()` consistently; one name must be canonical in examples and tests. v0.1.0 canonical name is `get()`.

### 8.2 Tracking model

- A thread-local active effect identifies the current subscriber during effect execution.
- Signals keep weak references to subscribers to avoid strong reference cycles.
- Each effect tracks the signals it currently depends on.
- Before rerun, old subscriptions are detached; dependencies are collected again.
- An RAII guard restores the previous active effect even if user code panics.
- Reads outside an active effect do not subscribe.
- `untracked` temporarily disables tracking and restores the prior tracking context.
- Recursive/re-entrant effect execution must be prevented or explicitly diagnosed.

### 8.3 Scheduling and batching

- Browser writes enqueue dirty effects and schedule one microtask flush.
- Multiple writes before the flush are coalesced.
- `batch` delays flushing until the outermost batch exits.
- Native tests use a deterministic synchronous/manual scheduler. The behavior must be documented and tested; tests must not rely on browser microtasks.
- Effects are deduplicated in the pending queue.
- Flush must have a documented policy for effects that write to signals during a flush.

### 8.4 Memo semantics

- A memo caches its last computed value.
- It recomputes when one of its tracked dependencies changes.
- Downstream subscribers are notified only when the new value is not equal to the cached value.
- Memo dependency tracking must not accidentally subscribe the memo's computation as an ordinary downstream effect.
- Cyclic memo dependencies are unsupported and must not cause an infinite flush.

### 8.5 Disposal and cleanup

- `EffectHandle::dispose()` is idempotent.
- Disposal detaches the effect from every subscribed signal and pending queue.
- Disposed effects never run again.
- DOM listener handles remove the listener and release the retained `Closure`.
- Component cleanup disposes all owned effects and listeners.
- `Drop` may perform best-effort cleanup, but explicit disposal is the guaranteed contract.

### 8.6 Panic safety

Native RAII guards must restore current-effect and batch-depth state during unwinding. The runtime must not leave the thread-local tracking state corrupted after a panic. `wasm32-unknown-unknown` treats arbitrary Rust panics as fatal traps, so recoverable WASM DOM/hydration failures use `Result`/`JsValue`; this policy is documented and tested.

## 9. DOM runtime (`solarix-dom`)

### 9.1 Node wrapper

```rust
pub struct DomNode(web_sys::Node);
```

The inner field is private. Public conversion/access methods must be minimal and checked. `DomNode` is WASM-only and must not leak into native SSR public signatures.

### 9.2 Required operations

- `clone_template(html: &str) -> Result<DomNode, JsValue>`
- `first_child(&self) -> Option<DomNode>`
- `next_sibling(&self) -> Option<DomNode>`
- `set_text_content(&self, text: &str) -> Result<(), JsValue>`
- `set_attribute(&self, name: &str, value: &str) -> Result<(), JsValue>`
- `remove_attribute(&self, name: &str) -> Result<(), JsValue>`
- `add_event_listener<F>(...) -> Result<EventListenerHandle, JsValue>`

The implementation must distinguish text-node mutation from element text-content replacement. Dynamic text slots should target a dedicated `Text` node so that setting text cannot erase sibling elements.

### 9.3 Event listeners

Canonical contract:

```rust
pub fn add_event_listener<F>(
    element: &DomNode,
    event: &str,
    handler: F,
) -> Result<EventListenerHandle, JsValue>
where
    F: FnMut(web_sys::Event) + 'static;
```

`EventListenerHandle` owns the `Closure` and removes the listener on disposal/drop. Do not call `Closure::forget()` unconditionally.

Event casts remain explicit in user Rust code. The runtime must not claim that every event target is an input element.

### 9.4 Template and node navigation

- Use a native `<template>` element and clone `template.content()` deeply.
- Do not use `DOMParser` for normal template cloning.
- Navigation paths must be generated from the parsed static tree, not guessed from whitespace.
- Whitespace normalization must be deterministic. The compiler must either preserve meaningful text nodes or normalize them consistently in both generated paths and template HTML.
- Dynamic slots require stable anchors/placeholder nodes that survive navigation.
- Browser HTML parsing behavior for table/select/void elements must be covered by tests where relevant.

## 10. SSR and hydration (`solarix-ssr`)

### 10.1 Escaping

Escape `&`, `<`, `>`, `"`, and `'` in text and attribute contexts. Text and attribute escaping must be separate functions if their rules differ. Escaping must be unit-tested.

### 10.2 State serialization

- Use `serde`/`serde_json` only for explicitly registered serializable state.
- State registration requires `Serialize` and a stable key.
- The serialized payload is emitted in `<script id="__SOLARIX_STATE__" type="application/json">`.
- Escape the payload safely for script-element context, including closing-script sequences and characters that can terminate or alter the script context.
- The client validates the versioned state envelope and exposes explicit registered values before creating hydration effects.
- Do not promise automatic serialization of every signal.

### 10.3 Markers and hydration

- Marker IDs are deterministic and assigned in depth-first order per component template.
- Marker scheme must distinguish dynamic text nodes from dynamic ranges (lists/conditionals).
- Hydration must scope marker lookup to the component root or use collision-safe component instance identifiers.
- Client and server must agree on marker kind, order, and nesting.
- Hydration attaches effects/listeners to existing nodes; it must not clone a second copy of the server-rendered tree.
- A structural mismatch is a strict hydration error in every build profile. The
  root remains unhydrated; explicit root-level remount is the only recovery and
  must report that hydration was abandoned. Silent duplicate rendering is
  forbidden.
- Hydration must not assume browser DOM node indexes remain valid if the browser parser normalizes invalid HTML. Only valid supported HTML structures are guaranteed.

### 10.4 Important v0.1.0 limitation

SSR/hydration is guaranteed only for components and expressions supported by both backends. Any construct that depends on browser-only APIs, non-serializable initial state, or nondeterministic output must be excluded from the hydration contract or explicitly marked client-only. The implementation must not advertise universal hydration.

## 11. Consumer integration

### 11.1 Client

A consumer:
1. declares ordinary Rust component functions and props structs in `.rsx`;
2. runs `solarix-c --target client`;
3. includes generated `.rs` from its Rust module tree;
4. builds the client for `wasm32-unknown-unknown`;
5. mounts the root component into a selected DOM container.

### 11.2 SSR application

The example uses three consumer crates:

```text
app/
├── ui/       # shared component source and props definitions
├── server/   # native Axum server and SSR output
└── client/   # WASM entry point and hydration
```

The exact sharing strategy must avoid compiling a WASM-only `DomNode` component signature as native SSR. Use target-specific generated modules/type aliases or separate generated entry modules, as specified by the compiler integration example.

### 11.3 Build integration

- CLI invocation is the required baseline.
- A `build.rs` helper is optional and not required for v0.1.0.
- Generated files should live under `src/generated/` and should be reproducible.
- Generated output should not be hand-edited.
- Workspace path dependencies are sufficient for the initial examples; crates.io publication is a release task only if the project owner elects to publish.

### 11.4 v0.2.0 development workflow

The v0.2.0 development workflow is specified in `DEV_SERVER_SPEC.md` and is
implemented as one new host-only package, `cargo-solarix`, around the existing
compiler and runtimes. No watcher, overlay, server, or protocol crates are
created. The required consumer path is:

```text
cargo install cargo-solarix
        ↓
solarix new app
        ↓
cargo run
        ↓
.rsx → client/SSR Rust → native/WASM builds → wasm-bindgen → local HTTP server
```

The scaffold is one Cargo package with `src/app.rsx`, target-aware
`src/client.rs` and `src/server.rs`, a generated `solarix-dev` host binary,
a root `index.html` shell, and `solarix.toml`. The existing three-crate SSR/client
workspace remains supported as an advanced layout but is not the default.

The workflow must provide:

- `solarix new` and `solarix init` scaffolding;
- `cargo run` startup as the only canonical post-scaffold development command;
- exactly one new package, `cargo-solarix`;
- automatic compilation of client and SSR outputs from one source generation;
- an internal health-checked SSR child behind a public supervisor port;
- automatic WASM and `wasm-bindgen` browser asset generation;
- a debounced watcher for `.rsx`, Rust, Cargo, build, and configuration files;
- generation IDs, hashes, manifests, atomic asset publication, and stale-build
  suppression;
- structured terminal diagnostics with generated-Rust-to-`.rsx` source mapping;
- a development-only browser error overlay rendered as safe text;
- the versioned `solarix-dev/v1` JSON WebSocket protocol;
- full page reload as a reliable fallback;
- root-scoped hot replacement with deterministic disposal and no automatic state
  preservation;
- the native client-side router (`ROUTER_SPEC.md`): `<Router>`, `<Route>`,
  `<Link>`, params, query, navigation, guards, scroll restoration, SSR route
  rendering, hydration, and SPA fallback;
- explicit production exclusion for watcher, diagnostics, reload, and HMR.

The workflow must not add a Virtual DOM, keyed reconciliation, implicit state
serialization, or arbitrary component-level state preservation.

## 12. Testing and acceptance

### 12.1 Reactive unit tests

Test:
- signal get/set/update;
- dependency tracking and re-tracking after conditional dependency changes;
- effect deduplication;
- batch coalescing and nested batches;
- untracked behavior;
- memo equality short-circuit;
- effect disposal and subscriber cleanup;
- panic-safe tracking/batch guards;
- writes during flush and re-entrancy policy.

### 12.2 Compiler snapshots

For every supported syntax class, assert `.rsx` input → exact `.rs` output:
- static element trees;
- static and dynamic attributes;
- dynamic text;
- event handlers;
- custom component tags with props and children;
- lists;
- conditionals;
- void elements;
- escaping;
- malformed syntax diagnostics;
- client and SSR outputs.

### 12.3 Browser E2E

- Counter mounts once.
- One click changes the intended text node.
- Unrelated static nodes retain identity.
- Dynamic attributes update correctly.
- Input event updates a signal and dependent text.
- Listener cleanup prevents callbacks after disposal.
- Conditional/list dynamic ranges update without duplicate nodes.

### 12.4 SSR/hydration

- HTML escaping is correct.
- State payload is safe against script termination.
- Marker IDs and marker kinds match across targets.
- Hydration does not duplicate nodes.
- Existing node identity is preserved.
- Mismatch produces the documented error.
- A hydrated counter responds to events.

### 12.5 Required quality gates

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
wasm-pack test --headless --chrome
```

If a browser runner is unavailable in a local environment, CI must run the browser test. A release cannot claim the browser acceptance criterion passed solely from native tests.

### 12.6 v0.2.0 development workflow gates

The v0.2.0 gate must execute the generated one-package scaffold, not only
unit-test internal modules. It must verify:

- `solarix new` creates a project and `cargo run` starts it;
- client and SSR are generated from one `.rsx` source;
- WASM and `wasm-bindgen` assets are generated without a manual
  `wasm-bindgen` installation;
- configuration errors, compiler errors, Rust errors, linker errors, server
  errors, and watcher errors reach the terminal and overlay;
- source diagnostics map generated Rust back to `.rsx` when possible;
- WebSocket reconnect and generation ordering work;
- a client-only change uses root HMR;
- an SSR change swaps the internal SSR child and performs full reload;
- failed builds preserve the active generation;
- old root effects, listeners, ranges, callbacks, and handles are disposed;
- production output does not expose watcher, WebSocket, overlay, or source
  diagnostics;
- the router gate covers route matching, `use_params()`, `use_query()`,
  `<Link>`/pushState navigation, `popstate`, scroll restoration, client guards,
  page replacement disposal, SSR route rendering, hydration parity, and the
  development server SPA fallback.

## 13. Milestones

| Milestone | Deliverables | Exit criteria |
|---|---|---|
| M1 — Reactive core and DOM | `solarix-reactivity`, `solarix-dom` | Reactive unit tests pass; browser counter updates one text node; cleanup works |
| M2 — Compiler | parser, validator, CLI, client/SSR codegen | Snapshot suite passes for all v0.1.0 syntax; unsupported syntax produces diagnostics |
| M3 — SSR and hydration | `solarix-ssr`, state collector, marker protocol, Axum example | Server HTML hydrates existing nodes without duplication; event interaction works |
| M4 — Examples and release | examples, docs, CI, crate metadata | All quality gates pass; docs and examples match this contract; tag `v0.1.0` |
| M5 — Development workflow | `cargo-solarix`, scaffold, watcher, assets, diagnostics, reload and root HMR | `DEV_SERVER_SPEC.md` and scaffold E2E tests pass; `cargo run` serves a working browser app and failed builds preserve the last known-good generation |

Dates are intentionally omitted. Milestones are complete only when their exit criteria pass, not when a calendar estimate expires.

## 14. v0.1.0 release checklist

- [x] Five crates exist and are versioned `0.1.0`.
- [x] Rust 2024 toolchain and WASM target are pinned/documented.
- [x] Props contract is implemented and demonstrated using ordinary Rust structs.
- [x] Compiler-generated Rust component invocation is implemented; public authoring remains JSX-like.
- [x] Parser supports the documented constrained grammar and rejects unsupported expression positions.
- [x] Unsupported constructs fail with source-located diagnostics.
- [x] Client output uses real DOM and no Virtual DOM.
- [x] Dynamic text and attributes update through fine-grained effects.
- [x] Event listeners have deterministic cleanup.
- [x] List/conditional dynamic-range behavior matches this contract.
- [x] SSR escaping and explicit state registration are implemented.
- [x] Hydration marker protocol is shared by both backends.
- [x] Axum SSR/hydration example works in the local WASM/native gates.
- [x] README and examples contain no unsupported syntax claims.
- [x] Local tests, clippy, and formatting gates pass.
- [x] Apache-2.0 `LICENSE` is present and correct.
- [x] Release notes document limitations.

## 15. v0.2.0 development checklist

- [x] Exactly one new package, `cargo-solarix`, contains all host development tooling.
- [x] `solarix new` creates a one-package consumer scaffold.
- [x] `solarix init` initializes an existing consumer application.
- [x] Development server starts from the consumer application with `cargo run`.
- [x] One `.rsx` source produces client and native SSR generations.
- [x] WASM and `wasm-bindgen` assets are published atomically.
- [x] The public supervisor swaps a healthy SSR child without changing its port.
- [x] File watcher debounces changes and rejects stale build publication.
- [x] Compiler and Cargo diagnostics appear in the safe-text browser overlay, with generated-to-`.rsx` source-map sidecars when spans are available.
- [x] `solarix-dev/v1` WebSocket handshake, reconnect, and generation ordering work.
- [x] Full reload works after a successful build.
- [x] Root hot replacement disposes the old root before activation.
- [x] HMR does not claim component, list, signal, memo, prop, or `Children` identity preservation.
- [x] Failed builds preserve the last known-good application.
- [x] Development endpoints and diagnostics are excluded from production.
- [x] Client-side router (`<Router>`, `<Route>`, `<Link>`, params, query, navigation, guards, scroll, SSR/hydration) is implemented and covered by `scripts/verify-v030-router.sh`.
- [x] Development server and production serving fall back route-like paths to the router.
- [x] The v0.2.0 release notes and migration guide match the tested behavior.

## 16. Decisions that must not be silently changed

The following are architecture-level decisions for v0.1.0:

1. `.rsx` is transpiled to `.rs`; Rust remains the type system and final compiler.
2. Props are normal Rust values and are supported in v0.1.0.
3. JSX-like custom component tags are supported in v0.1.0 and compile to ordinary Rust function calls plus typed props struct literals.
4. The browser renderer manipulates the real DOM and has no Virtual DOM.
5. Component functions do not rerun on reactive updates.
6. Client and SSR backends share deterministic slot ordering and marker semantics.
7. Hydration reuses server-rendered DOM.
8. Unsupported syntax is rejected, never silently approximated.

Any change to these decisions requires an explicit versioned contract update and corresponding questionnaire/README changes.
