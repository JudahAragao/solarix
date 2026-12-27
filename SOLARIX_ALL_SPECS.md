# Solarix v0.1.0 — Complete Architecture Specifications

---
# Document: README.md
# Solarix

**Contract:** v0.1.0 · **Targets:** WASM client + native Rust SSR · **Edition:** Rust 2024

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

Read in that order. MUST/MUST NOT are normative.

These specs do not add fragments, keyed reconciliation, spread props, `rsx!`, streaming SSR, Suspense, routing, global state, or multithreaded execution.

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

## Structure

```
crates/solarix-reactivity  # signals, effects, memos and scheduler (std only)
crates/solarix-dom         # clone_template, DOM navigation, events (web-sys)
crates/solarix-compiler    # CLI solarix-c: .rsx -> .rs (client + server)
crates/solarix-ssr         # HTML string generation on the server
crates/solarix             # meta-crate (re-exports)
examples/counter-client    # generated WASM counter vertical slice
examples/counter-ssr       # generated native SSR vertical slice
examples/ssr-axum          # ui/server/client workspace layout
```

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

### Text input with two-way binding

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

> Note: attributes like `value={...}`, `disabled={...}`, `class={...}` accept any Rust expression inside `{}`. Event handlers (`onClick`, `onInput`, etc.) capture signals with `move` so they outlive the component function.

The compiler emits code that clones a `<template>`, navigates to the exact text node, wraps `{count.get()}` in a `create_effect` and attaches the click directly to the real DOM button. The component runs exactly once; each click updates only that text node.

## Targets

- Client: `wasm32-unknown-unknown` (single-threaded; `Rc<RefCell>`, no `Arc<Mutex>`)
- Server: native Rust (Axum)

---
# Document: IMPLEMENTATION_CONTRACT_ADDENDUM.md
# Implementation Contract Addendum

**Version:** 0.1.0 · **Status:** Normative clarification to `IMPLEMENTATION_PLAN.md` and `IMPLEMENTATION_QUESTIONNAIRE.md`

## 1. Conflicts resolved

The existing plan/questionnaire establishes the architecture but leaves some operational behavior open. This addendum resolves the following without changing the product direction.

### 1.1 Public component syntax

The public syntax is JSX-like:

```rust
<Button disabled={props.disabled} primary={props.primary}>
    {props.label}
</Button>
```

Users MUST NOT write `Button(ButtonProps { ... })` as the public call-site syntax. That form is generated Rust only. Any plan/checklist wording suggesting component invocation through Rust expressions is superseded by this rule. Rust expressions remain valid inside `{...}` slots.

### 1.2 Props evaluation and ownership

Each prop expression MUST be evaluated exactly once, in source order. Non-`Copy` values move according to Rust rules. The compiler MUST NOT insert implicit `.clone()` calls, duplicate expressions, or hide ownership errors.

### 1.3 Children

`Children` is an owned, target-aware, one-shot rendering payload. It is not a VDOM and MUST NOT have unconditional `Clone`. Rendering consumes it once. v0.1.0 has no repeated-consumption mechanism; a consumer may render separate child payloads only by explicitly creating separate supported values.

### 1.4 Dynamic ranges

Every dynamic range has stable start/end anchors. Replacement removes only nodes between those anchors, preserves the anchors, inserts new output before the end anchor, and disposes the old range's resources. A range MUST NOT be rediscovered using stale child indexes or positional sibling assumptions.

### 1.5 Lifecycle

Each component instance owns a cleanup scope. Effects, listeners, nested components, and dynamic ranges register with it. Parent disposal recursively disposes descendants. If automatic ownership cannot be implemented, it must be explicitly marked incomplete; Solarix must not claim automatic cleanup.

### 1.6 Hydration

Hydration is strict by default. Validate markers, node kinds, element names, order, and range boundaries before attaching effects/listeners. Never clone a second tree or silently repair arbitrary DOM. Optional recovery is root-level client remount, explicitly configured and reported.

### 1.7 Panic policy

Native builds use `panic = "unwind"`. Owner guards and cleanup paths are tested
under native panic, and the panic remains observable. The browser target
`wasm32-unknown-unknown` cannot recover an arbitrary Rust panic: the runtime
must not advertise `catch_unwind` as a browser recovery mechanism. Recoverable
DOM, range and hydration failures use explicit `Result`/`JsValue` values, and
the hydration transaction disposes staged resources before returning the first
failure. The release profile is not `panic = "abort"`; this preserves native
cleanup while making the WASM limitation explicit. The hydration activation
boundary follows this policy: native activation panics remain observable after
cleanup, while `wasm32-unknown-unknown` cleans up and resumes the panic.
Recoverable client failures must be returned as `Result`/`JsValue` before
activation.

## 2. Fixed v0.1.0 invariants

1. `.rsx` -> `.rs`; `rustc` remains the Rust compiler.
2. Two targets: client DOM and native SSR.
3. No Virtual DOM or tree diff.
4. Components execute once per instance.
5. Effects update exact text/attribute/property slots or bounded ranges.
6. Static nodes remain stable during ordinary updates.
7. Lists replace their entire range; no keyed reconciliation.
8. Every effect/listener/range belongs to an owner scope.
9. SSR and client share AST traversal, slot IDs, and marker semantics.
10. Hydration reuses existing DOM and reports mismatches.

## 3. Additional release gates

- Parser ambiguity fixtures for `<`, generics, turbofish, closures, macros, strings, comments, and lifetimes.
- Compile-fail tests for moved/reused props and duplicate `Children` consumption.
- Re-entrant effect and writes-during-flush tests.
- DOM identity tests proving effects never retarget siblings.
- Range tests proving anchors survive and old listeners/effects are disposed.
- Event capture/bubble/cancellation/cleanup tests.
- SSR/client marker parity and deterministic output tests.
- Hydration tests for missing, duplicate, reordered, wrong-kind, and extra nodes.
- Failed hydration must not leave active listeners or duplicate DOM.
- Native panic cleanup and recoverable WASM construction-error cleanup are both tested; arbitrary WASM Rust panic recovery is not promised.

Any MUST-level change requires updating the relevant spec, plan, questionnaire, examples, and tests in one change set.

---
# Document: COMPILER_SPEC.md
# Compiler Specification

## 1. Responsibility

`solarix-compiler` recognizes the constrained markup grammar embedded in Rust expression positions and emits ordinary Rust. It is not a full Rust parser or type checker. Rust expressions should be preserved verbatim; `rustc` validates their syntax, types, visibility, and ownership.

## 2. Parsing model

Use three scanner modes:

1. **Rust mode:** preserve ordinary Rust source while tracking lexical state and delimiter nesting.
2. **Markup mode:** parse tag names, attributes, children, closing tags, and self-closing syntax.
3. **Rust-expression mode:** after `{`, scan to its matching `}` and preserve the exact source slice.

The compiler MUST NOT interpret every `<` as markup.

## 3. Rust/markup boundary

Markup is entered only at a documented expression-start position. For v0.1.0, use a conservative whitelist of expression positions rather than attempting to support every possible Rust grammar location.

The normative whitelist is: immediately after the keywords `return`, `else`, or
`if`; and immediately after `{`, `(`, `[`, `;`, `,`, `=`, `=>`, or `|` (ignoring
whitespace and comments). The implementation must keep this list synchronized
with the scanner; markup outside it remains Rust or receives an ambiguity
diagnostic.

A `<` begins markup only if:
- the scanner is in an allowed expression-start position;
- the following tokens match a valid Solarix tag start;
- the complete opening element can be structurally parsed;
- the context is not a Rust comparison, generic argument, turbofish, or continuation of another expression.

Examples such as `a < b`, `Vec::<T>::new()`, generic bounds, and `foo::<A, B>()` remain Rust. If the parser cannot disambiguate safely, it MUST issue an ambiguity diagnostic instead of guessing. Parentheses may be recommended to clarify expression boundaries.

## 4. Rust-aware balanced scanner

The scanner MUST handle nested `{}`, `()`, `[]`; normal/raw/byte strings; escaped quotes; char and byte-char literals; lifetimes; line comments; nested block comments; closures; macro token groups; `if/else`; `match`; and generic syntax containing `>`.

Delimiters inside strings/comments are inert. Preserve byte offsets and source spans. Regex-only brace matching is prohibited.

## 5. Grammar

```text
Markup          := Element
Element         := NativeElement | ComponentElement
NativeElement   := "<" HtmlName Attributes "/>"
                 | "<" HtmlName Attributes ">" Children "</" HtmlName ">"
ComponentElement:= "<" ComponentPath Props "/>"
                 | "<" ComponentPath Props ">" Children "</" ComponentPath ">"
Children        := (Text | RustSlot | Element)*
RustSlot        := "{" RustExpression "}"
Attribute       := Name | Name "=" StringLiteral
                 | Name "=" "{" RustExpression "}"
```

Native tags are lowercase HTML names. Custom components start uppercase; qualified paths such as `ui::Button` are supported. Opening and closing names must match. Void elements cannot have children. Spread syntax is unsupported.

Native attributes and custom props have separate validation paths. Duplicate attributes/props are errors. Event attributes apply only to native elements; event-looking component attributes are ordinary Rust props.

## 6. AST and source locations

Build a small source-located AST with element, component, text, and expression nodes. Every node/attribute has a span. Expression nodes retain their exact original source slice and byte range. The AST does not infer Rust expression types.

## 7. Code generation

- Slot IDs are sequential, deterministic, and assigned in depth-first source order per component template.
- Client and SSR use the same traversal and slot-ID algorithm.
- Generated code uses fully qualified Solarix paths, not injected wildcard imports.
- Custom tags generate ordinary Rust function calls plus typed props struct literals; this is generated output, not public syntax.
- Identical source/options/compiler version produce deterministic output.

Diagnostics include file, line, column, span, error code, and actionable message. Diagnose malformed/mismatched tags, duplicate attributes, invalid props, unsupported spreads, void-element children, unterminated slots, ambiguous `<`, and unsupported expression result categories.

Unsupported expression result categories are diagnosed syntactically (code `E-UNSUPPORTED_EXPR`) with a message naming the category. The four categories are exhaustive for v0.1.0:

1. **Empty slot** — `{}` (only whitespace or nothing between the braces).
2. **Top-level assignment expression** — `{ x = y }`, where `=` is at nesting level 0 and is not part of `==`, `=>`, `>=`, `<=`, `!=`, and is not part of a `let`/`mut` declaration. Comparison operators are explicitly excluded.
3. **Unit-producing block** — the block's last statement ends in `;` with no final expression (`{ let a = 1; }`, `{ foo(); }`).
4. **Items-only block** — the top level consists solely of item declarations with no final expression (`{ fn f() {} }`, `{ struct S; }`, `{ use x; }`).

Type-level result categories (for example, type mismatches, trait bounds) are left to `rustc` per §1. Anything syntactically ambiguous is passed to `rustc` without diagnosis — there are no false positives.

## 8. Required tests

Comparison vs markup; generics/turbofish; nested closures; raw strings with hashes; char vs lifetime; nested comments; macros; `if`/`match`; qualified components; mismatched tags; void elements; duplicate props; deterministic client/SSR IDs; compile-pass and compile-fail fixtures.

Full Rust parsing, macro expansion, arbitrary markup positions, fragments, spreads, and automatic ambiguity recovery are deferred.

---
# Document: COMPONENT_MODEL_SPEC.md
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

v0.1.0 has no repeated-consumption mechanism; a consumer may render separate child payloads only by explicitly creating separate supported values.

## 5. Component scope

Every invocation runs under a component owner scope. Effects, listeners, nested component scopes, and dynamic ranges register with it. Unmounting the component disposes descendants and their resources before releasing the root DOM range.

## 6. Target-specific output

Client components return WASM-only `DomNode`; SSR components return the native SSR output abstraction. The facade may expose target-specific aliases but must not make `DomNode` appear available on native builds. A compiling three-crate UI/server/client example is required.

## 7. Compile-fail tests

Moved prop reused; prop expression evaluated twice; children supplied without field; children consumed twice; invalid borrowed temporary; wrong target node type; unknown/missing fields.

Spread props, implicit defaults, automatic cloning, repeatable children factories, rerendering, and multiple roots are deferred.

---
# Document: REACTIVITY_SPEC.md
# Reactivity Runtime Specification

## 1. Model and API

Single-threaded `Rc`/`Weak`/`RefCell`; no `Send`/`Sync` promise and no DOM dependency.

```rust
create_signal<T: 'static>(value: T) -> (ReadSignal<T>, WriteSignal<T>);
ReadSignal<T: Clone>::get() -> T;
WriteSignal<T>::set(value: T);
WriteSignal<T>::update<F: FnOnce(&mut T)>(&self, f: F);
create_effect<F: FnMut() + 'static>(f: F) -> EffectHandle;
create_memo<T, F>(f: F) -> Memo<T>
where T: PartialEq + Clone + 'static, F: FnMut() -> T + 'static;
Memo<T: Clone>::get() -> T;
untracked(FnOnce() -> R) -> R;
batch(FnOnce() -> R) -> R;
EffectHandle::dispose();
```

## 2. Ownership graph

Signals own values and weak subscriber references. Effects own callbacks and dependency identities. Effects do not get strongly owned by signals. Component scopes own effect handles. Dead weak references are compacted.

## 3. Tracking

A thread-local active-effect context is installed/restored with an RAII guard. Tracked reads register the dependency. Before rerun, detach old subscriptions; new reads rebuild them.

A read clones/obtains the value under a short borrow, releases the borrow, then registers dependency. Never invoke user callbacks while holding signal/effect `RefCell` borrows.

## 4. Borrow-safe notification

Every write uses two phases:

**A. Mutate and snapshot:** acquire mutable signal borrow, update value, copy live weak subscriber handles, compact dead entries, release borrow.

**B. Schedule:** upgrade handles and enqueue/mark effects dirty outside the signal borrow. Never execute callbacks during notification.

The `update` closure runs while the value borrow is held (inherent to
`FnOnce(&mut T)`); the mutable borrow is released before subscribers are
notified. Recursive same-signal reads/writes from inside the closure are a
borrow error.

## 5. Effect execution

An effect cannot recursively execute itself. If invalidated while running, mark it for one later rerun. Multiple invalidations before execution coalesce. Before each run detach old dependencies; during run track new reads.

## 6. Memos

Recompute without holding the memo's internal borrow. Compute into a local, briefly compare/replace cache, release borrow, then notify downstream only if `PartialEq` differs.

## 7. Panic safety and disposal

On native targets, RAII restores tracking, running, batch, and scheduler state after unwind. The runtime must not retain a partially borrowed graph. `dispose()` is idempotent: mark disposed, detach dependencies, remove/skip queued work, and prevent future runs. `Drop` is best-effort; explicit disposal is normative. `wasm32-unknown-unknown` cannot recover an arbitrary Rust panic after it traps, so recoverable DOM/hydration construction failures must be represented as `Result`/`JsValue` rather than a panic.

The runtime also exposes deferred effect construction (`create_effect_deferred`),
explicit activation (`EffectHandle::activate`), and `prime` for hydration
transactions. `Memo::get` relies on the invariant that `create_memo` initializes
its cache before returning.

## 8. Tests

Nested writes; effects writing other signals; self-invalidation; conditional dependency changes; dead weak refs; memo equality suppression; panic restoration; disposal while queued; disposal during parent teardown.

---
# Document: SCHEDULER_SPEC.md
# Scheduler Specification

## 1. Guarantees

The scheduler is deterministic, deduplicated, and non-recursive. Browser work flushes in a microtask. Native tests use a deterministic manual/synchronous adapter.

## 2. Effect states and queue

States: `Clean`, `Queued`, `Running`, `Disposed`.

`Clean -> Queued` on invalidation. Repeated invalidations while queued do nothing. Invalidation while running sets `rerun_requested`; it never recursively invokes the effect. FIFO order is based on first invalidation. An effect is present at most once in the queue. Queue entries must not keep disposed effects alive.

## 3. Flush algorithm

For each queued effect:
1. skip if disposed;
2. mark `Running`;
3. detach previous dependencies;
4. execute callback with tracking active;
5. restore tracking/running state through RAII;
6. if invalidated while running, enqueue once at the tail;
7. otherwise mark `Clean`.

New work produced during a flush is appended to the same outer flush and processed after already queued work, until the queue is empty or a safety budget is reached.

## 4. Writes during flush — normative policy

Writes during a flush do not recursively flush or interrupt the current callback. They enqueue affected effects at the FIFO tail of the current outer flush.

- Already queued effects keep their order.
- Multiple writes before an effect's turn coalesce.
- An effect invalidated while running is rerun once after it returns.
- There are no transaction snapshots: each read sees the current value at read time.
- Self-recursive stack execution is forbidden.

A configurable operation/iteration budget detects infinite reactive cycles.
Exceeding it aborts the flush with a diagnostic while queued work remains
queued; a subsequent flush repeats the diagnostic until the offending effect is
disposed. Work must not be silently dropped.

## 5. Batch

Nested batches increment depth. Writes enqueue but do not execute while depth > 0. When the outermost batch exits, request one flush. RAII restores depth during unwind. After panic, pending work remains safe or is cancelled under the documented panic policy; scheduler state must never be corrupted.

## 6. Browser and native adapters

WASM schedules at most one microtask for pending work. A write during a flush does not schedule a nested microtask; the current flush drains it. Native tests expose deterministic `flush_pending()` and queue inspection, without wall-clock timing.

## 7. Panic policy

Native effect panics unwind the current flush. RAII restores tracking, running,
batch and scheduler state; the panic is not swallowed and remaining queued work
stays pending. Native tests cover this behavior.

If a native effect writes another signal during its initial run, the resulting
cross-effect work is appended to the current deterministic flush according to
the same FIFO rules; it is never executed recursively.

`wasm32-unknown-unknown` does not provide recoverable Rust unwinding: an
arbitrary Rust panic becomes a fatal trap in the browser. The WASM scheduler
therefore does not claim to catch or continue after arbitrary effect panics.
Public DOM/hydration construction failures that are expected to be recoverable
must return `Result`/`JsValue`; WASM tests cover cleanup for those error paths.

## 8. Ordering

FIFO by first invalidation is guaranteed. Global topological order across arbitrary effects is not. Use memos for derived values.

---
# Document: DOM_RUNTIME_SPEC.md
# DOM Runtime Specification

## 1. Principle

Effects MUST capture stable node identities during initial binding. They MUST NOT rediscover targets by positional traversal on every update.

## 2. Template creation

Compiler emits static HTML plus a deterministic slot manifest. Client creates a native `<template>`, sets static HTML, and deep-clones `template.content()`. `DOMParser` is not used in the normal template path.

## 3. Stable handles

Internal typed handles represent exact targets:

```rust
struct TextSlot { node: web_sys::Text, owner: ScopeId }
struct AttributeSlot { element: web_sys::Element, kind: AttributeKind, owner: ScopeId }
struct RangeSlot {
    parent: web_sys::Node,
    start: web_sys::Comment,
    end: web_sys::Comment,
    owner: ScopeId,
}
```

The initial resolver walks the known static template once in deterministic preorder and resolves markers/manifest entries. Effects capture these handles.

## 4. Why indexes are not runtime identity

Child indexes and `first_child`/`next_sibling` are acceptable during one-time binding because the template is static. They are fragile after dynamic insertions, nested components, or external mutations. Once resolved, updates use the captured `Text`, `Element`, or anchor references.

## 5. Slot manifest

Each entry includes template/component identity, slot ID, slot kind (`Text`, `Attribute`, `Property`, `Event`, `Range`), expected tag/node kind, marker/path identity, and source span. Resolver validates type and stores handle. Missing/wrong-kind slots are errors, never guessed.

## 6. Mutation

Dynamic text targets a dedicated `Text` node bracketed by its versioned start/end markers (`tN`/`teN`). Hydration requires that text node to already exist; it never creates a missing text node. Dynamic attributes target the exact element. Boolean attributes use presence/absence. DOM properties use typed mappings, not blanket stringification. Fallible DOM operations return `Result`.

## 7. Typed properties

The initial v0.1.0 mapping covers string `value`, boolean `checked`, `disabled`, `selected`, `required`, `multiple`, and `readOnly`, plus native integer setters for `tabIndex`, `maxLength`, and `minLength`. Unsupported typed properties fail explicitly; they are not silently stringified.

## 8. External mutation

Arbitrary external DOM mutation is not reactive in v0.1.0. Once a managed node has been mounted, removing or reparenting it—even into another `DocumentFragment`—makes the handle stale; runtime reports an error and must not bind another node. A root exposes explicit `dispose()` and `unmount()` operations for deterministic teardown.

Generated fallible operations use `handle_result`: ordinary mounting reports a
JavaScript exception, while a hydration root records the first `Result` failure
for the root transaction. This prevents an expected structural/construction
failure from activating a partial hydrated tree.

## 9. Tests

Text updates only its node; sibling insertion never retargets effects; nested ranges preserve slot identity; detached handles report errors; attribute/property targets are correct; repeated mounts resolve deterministically.

---
# Document: DYNAMIC_RANGES_AND_LISTS_SPEC.md
# Dynamic Ranges and Lists Specification

## 1. Scope

Rust `if` expressions and iterator expressions are supported in dynamic child slots. v0.1.0 uses whole-range replacement, not keyed reconciliation.

## 2. Range representation

Each dynamic slot has stable start/end anchors under one parent. `RangeHandle` owns parent, anchors, slot identity, and the current child resource scope.

## 3. Replacement transaction

1. Evaluate the new expression and build pending output under a fresh scope.
2. Validate that anchors still share the expected parent and are correctly ordered.
3. Dispose old range scope.
4. Remove only nodes strictly between anchors.
5. Insert new nodes immediately before end anchor in source order.
6. Attach new scope to the range.
7. On preparation failure, dispose pending scope and leave old content intact.

Anchors are never removed during replacement. Never clear the parent or rediscover the range using a stale child index. If commit fails after old content removal, restore the previously removed nodes in their original order, dispose the pending scope, and report a failed update; never claim success.

## 4. Conditionals

Both branches must produce the supported node/range type. Switching branch disposes previous branch scope and mounts the new branch between the same anchors. Empty output leaves anchors adjacent.

## 5. Iterators

Render items in iterator order. On rerun, replace the whole range. Item components are recreated; old effects/listeners are disposed. Stable per-item identity and keyed moves are not promised. `key` has no special semantics unless it is an ordinary declared prop.

Each item gets a child scope. If building item N fails, dispose all pending item scopes; preserve old mounted range if failure happened before commit.

## 6. Re-entrancy

A range effect invalidating itself is queued for a later scheduler pass. It must not recursively replace its range during the current commit.

## 7. SSR/hydration

SSR emits matching start/end markers. Hydration validates and adopts existing nodes between anchors; it does not clone duplicate content. Fallible range preparation must dispose a pending scope and preserve the mounted range when construction fails.

## 8. Tests

Empty/one/many nodes; conditional transitions; list growth/shrink/reorder/empty; anchors retain identity; old listeners stop firing; old effects stop updating detached nodes; partial construction failure cleans up; nested ranges; hydration adopts existing nodes.

---
# Document: EVENTS_SPEC.md
# Events Specification

## 1. Model

Native element event attributes such as `onClick={...}` compile to direct DOM listeners. v0.1.0 does not use delegated events. Event-looking attributes on custom components are ordinary Rust props.

## 2. Listener descriptor

Internal descriptor contains event name, callback, capture, passive, once, prevent-default, stop-propagation, and owning scope. The public syntax may initially expose only `onEvent={closure}` with default options; unsupported modifiers must be rejected, not guessed.

## 3. Defaults

- `capture = false`
- `passive = false`
- `once = false`
- no implicit `prevent_default`
- no implicit `stop_propagation`

Solarix must not infer that submit/click should cancel browser defaults. Cancellation is explicit.

## 4. Propagation and cancellation

Preserve native DOM capture, target, and bubble semantics. `stopPropagation` stops further propagation; `stopImmediatePropagation` stops later listeners on the same target where supported. Passive listeners cannot prevent default; reject an incompatible passive + prevent-default configuration.

Handlers receive native `web_sys::Event` or a typed wrapper. Target casts remain explicit and fallible.

## 5. Listener ownership

`add_event_listener` returns an owning handle retaining the `Closure`, target, event name, and capture/options data. Disposal removes the exact listener and releases the closure. The owning component/range scope disposes it on unmount/replacement. Unconditional `Closure::forget()` is prohibited.

For `once`, update handle state after the browser removes the listener; later disposal remains idempotent and releases the closure.

## 6. Tests

Capture/bubble order; default prevention; passive constraints; stop propagation;
`stopImmediatePropagation` for later same-target listeners; once; unmount
cleanup; list replacement cleanup; closure release; signal updates inside
handlers.

---
# Document: SSR_HYDRATION_SPEC.md
# SSR and Hydration Specification

## 1. Guarantee

The same supported `.rsx` source compiles to client DOM and native SSR. The guarantee is structural equivalence for the documented shared subset, not identical runtime types.

Both backends consume the same AST/slot manifest and share element/attribute rules, escaping semantics, traversal order, slot IDs/kinds, range boundaries, and deterministic component invocation order.

## 2. Determinism

Hydratable output must not depend on independently generated random values, independent current-time reads, nondeterministic map iteration, environment branches that change structure, or unregistered server-only state. Environment-specific regions must be explicitly client-only or outside the hydration guarantee.

## 3. Escaping and state

Use context-appropriate escaping for text (`&`, `<`, `>`), quoted attributes (`&`, `<`, `>`, `"`, `'`), and JSON script payloads. Escape closing-script sequences safely. Never concatenate untrusted values as raw HTML. The public SSR API accepts child output only through the explicit `TrustedHtml` boundary used by compiler-generated output; plain `String`/`&str` are not raw-HTML inputs.

Only explicitly registered serializable state is emitted. Registration has a stable key, serializable value, and root/component scope. No automatic serialization of all signals or props. Duplicate keys/unsupported values are errors. The emitted payload is a versioned JSON envelope with `version` and an object-valued `values` member; the client validates script type, JSON syntax, envelope shape, and protocol version before activating hydration.

## 4. Marker protocol

Markers are deterministic, sequential, depth-first, and scoped to one root. Marker IDs are unique within one hydration root; the compiler guarantees uniqueness per compilation unit by threading one slot counter through every fragment and component-children builder. They distinguish at least dynamic text slots (`tN` followed by a dedicated text node and `teN`), dynamic child ranges, and component/root boundaries where needed. Client and SSR use the same slot traversal algorithm. Marker schema has a version.

## 5. Hydration algorithm

1. Read/validate state payload and protocol version.
2. Resolve expected root and slot manifest.
3. Traverse existing DOM once to locate markers and expected elements.
4. Validate node kind, tag/namespace, marker identity/order, and range boundaries.
5. Build stable handles to existing nodes.
6. Adopt existing dynamic-range content.
7. Attach effects/listeners only after structural validation succeeds.
8. Mark root hydrated.

Hydration MUST reuse the exact server nodes and MUST NOT clone a second tree. No listener is attached before validation completes.

## 6. Mismatch taxonomy

Missing/duplicate marker; unexpected marker kind; wrong tag/namespace; wrong node kind; reordered markers; missing static node; unexpected extra node in strict region; incompatible state version; unsupported/nondeterministic region.

Diagnostic includes root/component identity, slot ID, expected vs actual node/marker, and source span when available.

## 7. Recovery

Strict failure is default: leave root unhydrated and report structured diagnostics. Optional recovery is explicit root-level client remount: dispose partial hydration resources, replace only the failed root container contents, mount once, and report hydration abandonment. No silent subtree patching or partial success.

The client API exposes `read_hydration_state()` for explicit state consumption
and `HydrationState::get(key)` for registered values. `diagnose_hydration_template`
returns a structured `HydrationDiagnostic` without activating the root. During a
generated transaction, `handle_result` records the first recoverable failure;
listeners and effects are activated only when the complete render succeeds.

## 8. Tests

Marker parity; escaping; safe JSON; deterministic output; successful hydration preserves node object identity; missing/duplicate/reordered/wrong-kind/extra nodes; state version mismatch; no listeners on failed validation; explicit remount; no duplicate DOM.

---
# Document: MEMORY_LIFECYCLE_SPEC.md
# Memory and Component Lifecycle Specification

## 1. Ownership goal

Every effect, listener, dynamic range, and component instance has a clear owner and deterministic teardown. Avoid strong cycles, leaks, stale callbacks, and updates to detached DOM.

## 2. Scope tree

```text
RootScope
└── AppComponentScope
    ├── Effect
    ├── EventListener
    ├── ChildComponentScope
    │   ├── Effect
    │   └── EventListener
    └── DynamicRangeScope
        ├── ItemScope
        └── ItemScope
```

Parents own child scopes downward. Child resources must not strongly own parents; use weak parent references or explicit downward ownership.

## 3. Internal owner contract

An internal `OwnerScope` supports child creation, resource registration, idempotent disposal, disposed-state checks, and RAII installation as current owner. It owns effect/listener/range handles. If a resource is created outside an owner, it must be returned as an explicit handle or produce a clear ownership contract—never silently leak.

## 4. Creation and nesting

Component construction installs an owner guard. Nested component calls create child scopes and restore the parent owner on return. Effects/listeners created during construction register with the active scope. Native panics during construction unwind through the guard and dispose resources already registered to the incomplete scope. On `wasm32-unknown-unknown`, arbitrary Rust panics are fatal traps; recoverable construction failures must return `Result` and dispose the incomplete scope before returning.

## 5. Disposal order

1. Mark scope as disposing; reject new registrations.
2. Dispose child scopes depth-first.
3. Dispose event listeners.
4. Dispose effects and remove pending work.
5. Dispose dynamic-range resources.
6. Run remaining user cleanup callbacks.
7. Release DOM references and mark disposed.

Implementation may refine listener/effect order if callbacks cannot touch detached nodes; selected order must be consistent and tested. Cleanup should attempt remaining resources even if one cleanup callback fails/panics.

## 6. DOM ownership

A component scope owns its root node/range. `DomNode::dispose()` explicitly disposes the associated root scope, and `DomNode::unmount()` disposes it before removing the exact root node from its parent. Parent unmount disposes descendants before removing the parent DOM. Child scope cannot outlive the range containing its nodes. Range callbacks retain only a weak owner reference, so the owner/effect/range graph has no strong cycle.

## 7. Forbidden leak patterns

No unconditional `Closure::forget`; no strong signal-to-effect cycle; no callback retained after dispose; no stale range handle after replacement; no listener after unmount; no pending queue entry that resurrects a disposed effect.

## 8. Tests

Nested teardown; repeated dispose; parent-before-child; disposal while queued/during flush; native panic during construction/cleanup; recoverable WASM construction errors; list replacement; listener closure released; no post-unmount DOM mutation.
