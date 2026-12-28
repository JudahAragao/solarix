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

This order is normative. Cleanup attempts remaining resources even if one
cleanup callback fails. Native cleanup panics are captured, the remaining
resources are released, and the first panic is returned as
`ScopeDisposeError::CleanupPanicked` after the cleanup pass.
Recoverable WASM cleanup failures are returned as `Result`/`JsValue`; arbitrary
WASM panic recovery is not promised.

## 6. DOM ownership

A component scope owns its root node/range. `DomNode::dispose()` explicitly disposes the associated root scope, and `DomNode::unmount()` disposes it before removing the exact root node from its parent. Parent unmount disposes descendants before removing the parent DOM. Child scope cannot outlive the range containing its nodes. Range callbacks retain only a weak owner reference, so the owner/effect/range graph has no strong cycle.

## 7. Forbidden leak patterns

No unconditional `Closure::forget`; no strong signal-to-effect cycle; no callback retained after dispose; no stale range handle after replacement; no listener after unmount; no pending queue entry that resurrects a disposed effect.

## 8. Tests

Nested teardown; repeated dispose; parent-before-child; disposal while queued/during flush; native panic during construction/cleanup; recoverable WASM construction errors; list replacement; listener closure released; no post-unmount DOM mutation.
