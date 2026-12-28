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
its cache before returning. `create_effect` runs synchronously on native and
creates an active effect. `create_effect_deferred` creates an inactive effect;
`prime` performs one tracked run without enabling future notifications, and
`activate` enables future scheduling. Dropping an `EffectHandle` calls the same
idempotent disposal path as `dispose`.

Memos are eager: the computation runs once during creation, then runs in the
scheduler when dependencies invalidate. A memo is registered with the current
owner when an owner exists. Downstream subscribers are notified only after the
cached value changes according to `PartialEq`.

## 8. Tests

Nested writes; effects writing other signals; self-invalidation; conditional dependency changes; dead weak refs; memo equality suppression; panic restoration; disposal while queued; disposal during parent teardown.
