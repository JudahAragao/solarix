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
