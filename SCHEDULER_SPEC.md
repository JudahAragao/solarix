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

The default budget is `100_000` effect operations. Native `flush_pending()`
returns after recording the cycle diagnostic and leaves the queue intact
(`scheduler_error()` peeks it; `take_scheduler_error()` clears it); it does not
panic. WASM reports recoverable construction/scheduler errors through the
development diagnostic bridge (`globalThis.__solarix_scheduler_error`, shown
as the `E-SCHEDULER-CYCLE` overlay diagnostic by `solarix dev`, with a
`console.error` fallback) and never recursively flushes.

## 5. Batch

Nested batches increment depth. Writes enqueue but do not execute while depth > 0. When the outermost batch exits, request one flush. RAII restores depth during unwind. After panic, pending work remains safe or is cancelled under the documented panic policy; scheduler state must never be corrupted.

## 6. Browser and native adapters

WASM schedules at most one microtask for pending work. A write during a flush does not schedule a nested microtask; the current flush drains it. Native writes outside a batch flush synchronously; writes inside a batch flush when the outermost batch exits. Native tests expose deterministic `flush_pending()` and queue inspection, without wall-clock timing.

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
