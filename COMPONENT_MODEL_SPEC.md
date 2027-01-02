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

## 8. v0.4.0 additions

- **`rsx!` authoring**: markup is written as `rsx! { ... }` inside `.rs` files.
- **`SpreadProps`**: opt-in trait in `solarix::props`:
  `fn spread_into<F>(&self, f: F) where F: FnMut(&str, &dyn std::any::Any)`.
  `{...props}` on a native element lowers to
  `::solarix::spread_props(&props, |name, value| ...)`. The generated callback
  accepts `bool`, `i32`, `String`, and `&'static str` values; other value types
  are a compile error. The macro does not expand unknown fields; a missing
  implementation is a `rustc` trait-bound error naming `SpreadProps`. Component
  prop spreading is rejected with `E-SPREAD-COMPONENT`.
- **Owner-scoped context**: `createContext<T>(default) -> Context<T>`,
  `useContext<T>(&Context<T>) -> T`, and `Context::provide(value, f)`.
  `<ctx.Provider value={value}>children</ctx.Provider>` is the provider
  component form; only the `value` prop is accepted. On the client the value is
  stored in the provider's `OwnerScope` (child scope) and is visible to
  descendants through the scope parent chain; disposal drops it. On SSR the
  value is held by an RAII provider guard for the duration of the children
  render. `useContext` reads the active owner scope chain first on the client,
  then the provider stack, then the context default. Errors:
  `E-PROVIDER-VALUE` for a missing/empty value and `E-PROVIDER-ATTR` for extra
  props.
- **`ContextProviderProps<T>`**: target-aware props shape with `value` and
  `children: Children`, for custom provider components.
- **`createStore<T>(value)`**: thin alias over `create_signal` returning
  `(ReadSignal<T>, WriteSignal<T>)`; no hidden global state.

Implicit defaults, automatic cloning, repeatable children factories,
rerendering, fragments, multiple roots, and automatic component prop spreading
remain deferred.
