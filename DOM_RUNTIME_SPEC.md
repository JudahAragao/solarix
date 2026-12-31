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

The manifest is versioned by `solarix:v1`. Text slots use
`<!--solarix:v1:tN--><zero-width-text><!--solarix:v1:teN-->`; ranges and
component boundaries use `<!--solarix:v1:rsN-->` and
`<!--solarix:v1:reN-->`. IDs are unique within a root and allocated in
depth-first order. A manifest entry's generated path is a physical child-node
path used only during initial resolution; marker identity is the hydration
identity.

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

## 10. v0.2.0 development replacement

Development hot replacement is root-scoped. Before a new generated client root
is activated, the current root MUST be disposed through the same public
ownership path used for ordinary unmounting. Disposal includes effects,
listeners, child scopes, range resources, callbacks, and DOM references.

The replacement MUST validate and construct the new root before exposing it as
active. A failed construction or hydration leaves no partially active new
root. The development bridge MUST NOT retarget old effects to new DOM nodes or
reuse stale slot handles.

Root replacement does not preserve component identity, keyed list identity,
signals, memos, props, `Children`, or arbitrary application state. No state
crosses the replacement boundary in v0.2.0.

The v0.2.0 development contract does not provide automatic state
serialization; signals, memos, props, `Children`, component identity, and list
identity are recreated on replacement. The generated client bootstrap exposes
`mount`, `hydrate`, and `dispose` operations through `wasm-bindgen`, and the
development bridge must call `dispose` before loading the next generation.

Root lifecycle is explicit: `mount` creates and appends a root, `hydrate`
adopts an existing root, `dispose` releases resources without removing DOM,
and `unmount` releases resources and removes the exact root node. Repeated
`dispose`/`unmount` is idempotent; `mount` and `hydrate` reject an already
active root. Hydration writes `data-solarix-hydrated="solarix:v1"` only after
all effects/listeners are activated successfully, and validates the optional
state payload/protocol before rendering.

## 11. Stylesheet injection

`inject_styles(styles: &[(&str, &str)])` manages compiler-embedded CSS in the
document `<head>`. For each `(key, css)` pair in order it adopts an existing
`<style data-solarix-css="key">` with equal content, updates it when content
differs (root HMR), or creates it when missing. After processing, it removes
`<style data-solarix-css>` elements whose key is not present. Generated
`mount` and `hydrate` call `inject_styles(SOLARIX_STYLES)`; a `.css` change
uses root HMR and updates styles without a page reload. Failures return `Err`.
