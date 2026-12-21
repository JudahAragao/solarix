//! Fine-grained reactive system for Solarix.
//!
//! This is the **empty skeleton** of pillar 1 (milestone M1).
//! It should contain, in ~150 lines of pure Rust (`std` only, single-threaded):
//!   - `create_signal` -> `(ReadSignal, WriteSignal)`
//!   - `create_effect<F>(f: F)`
//!   - `create_memo<T, F>(f: F) -> Memo<T>`
//!   - `untracked` and `batch`
//!
//! Planned implementation: `Rc<RefCell<...>>` (WASM in the browser is
//! single-threaded; no `Arc<Mutex>` nor `Send`/`Sync` problems).
//! Dependency tracking via `thread_local!` of the "current effect"
//! and notifications queued in a microtask (automatic batching).
//!
//! No public API yet — to be filled in M1.

#[cfg(test)]
mod tests {
    #[test]
    fn placeholder_compiles() {
        // Ensures the crate compiles before M1.
    }
}
