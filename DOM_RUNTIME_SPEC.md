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
