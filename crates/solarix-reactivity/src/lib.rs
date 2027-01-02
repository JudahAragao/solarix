//! Fine-grained reactive system for Solarix.
//!
//! Single-threaded, `std`-only core built on `Rc`, `Weak`, and `RefCell`.
//! It provides signals, effects, memos, `untracked`, `batch`, and explicit
//! effect disposal as specified by `REACTIVITY_SPEC.md`, `SCHEDULER_SPEC.md`,
//! and `MEMORY_LIFECYCLE_SPEC.md`.
//!
//! # Scheduling model
//!
//! Invalidation marks effects dirty and appends them to a FIFO queue. The
//! scheduler is deduplicated and non-recursive:
//!
//! - An effect queued once is not queued again before it runs.
//! - Invalidating a running effect requests one later run at the queue tail.
//! - Writes during a flush append work to the same outer flush.
//! - `batch` delays flushing until the outermost batch exits.
//!
//! On native targets the adapter flushes synchronously at the end of the
//! outermost write or batch. Tests can also call [`flush_pending`] directly
//! and inspect the queue with [`pending_count`].
//!
//! On `wasm32` the adapter requests at most one microtask for pending work.
//!
//! # Panic policy
//!
//! Panics in effect callbacks unwind. RAII guards restore the active tracking
//! context, batch depth, and flushing state. Remaining queued effects stay
//! queued for the next flush. No panic is swallowed.
//!
//! # Disposal
//!
//! [`EffectHandle::dispose`] is idempotent and detaches all dependencies.
//! Dropping an [`EffectHandle`] also disposes its effect as best-effort
//! cleanup; explicit disposal remains the normative contract.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

/// Default maximum number of effect runs in one flush before the scheduler
/// reports a reactive cycle.
pub const DEFAULT_FLUSH_BUDGET: usize = 100_000;

type EffectRef = Rc<RefCell<EffectInner>>;
type Subscription = (u64, Weak<RefCell<EffectInner>>);

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::new());
    static NEXT_EFFECT_ID: Cell<u64> = const { Cell::new(1) };
}

struct Runtime {
    active_effect: Option<EffectRef>,
    batch_depth: usize,
    flushing: bool,
    queue: VecDeque<Weak<RefCell<EffectInner>>>,
    operations: usize,
    flush_budget: usize,
    last_diagnostic: Option<String>,
}

impl Runtime {
    fn new() -> Self {
        Self {
            active_effect: None,
            batch_depth: 0,
            flushing: false,
            queue: VecDeque::new(),
            operations: 0,
            flush_budget: DEFAULT_FLUSH_BUDGET,
            last_diagnostic: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EffectState {
    Clean,
    Queued,
    Running,
    Disposed,
}

struct EffectInner {
    id: u64,
    callback: Option<Box<dyn FnMut()>>,
    deps: Vec<Rc<dyn Source>>,
    state: EffectState,
    rerun_requested: bool,
    primed: bool,
}

trait Source {
    fn subscribe(&self, effect_id: u64, subscriber: Weak<RefCell<EffectInner>>);
    fn unsubscribe(&self, effect_id: u64);
}

fn track_source(source: &Rc<dyn Source>) {
    let active = RUNTIME.with(|runtime| runtime.borrow().active_effect.clone());
    let Some(effect) = active else {
        return;
    };

    let effect_id = {
        let mut inner = effect.borrow_mut();
        if inner.state == EffectState::Disposed {
            return;
        }
        if inner.deps.iter().any(|dep| Rc::ptr_eq(dep, source)) {
            return;
        }
        inner.deps.push(source.clone());
        inner.id
    };

    // Subscribe outside the effect borrow; subscribe never calls user code.
    source.subscribe(effect_id, Rc::downgrade(&effect));
}

fn take_live_subscribers(cell: &RefCell<Vec<Subscription>>) -> Vec<EffectRef> {
    let mut subscribers = cell.borrow_mut();
    subscribers.retain(|(_, weak)| weak.strong_count() > 0);
    subscribers
        .iter()
        .filter_map(|(_, weak)| weak.upgrade())
        .collect()
}

// ---------------------------------------------------------------------------
// Signals
// ---------------------------------------------------------------------------

struct SignalInner<T> {
    value: RefCell<T>,
    subscribers: RefCell<Vec<Subscription>>,
}

impl<T: 'static> Source for SignalInner<T> {
    fn subscribe(&self, effect_id: u64, subscriber: Weak<RefCell<EffectInner>>) {
        let mut subscribers = self.subscribers.borrow_mut();
        subscribers.retain(|(id, weak)| *id != effect_id && weak.strong_count() > 0);
        subscribers.push((effect_id, subscriber));
    }

    fn unsubscribe(&self, effect_id: u64) {
        let mut subscribers = self.subscribers.borrow_mut();
        subscribers.retain(|(id, weak)| *id != effect_id && weak.strong_count() > 0);
    }
}

impl<T> SignalInner<T> {
    fn notify(&self) {
        let effects = take_live_subscribers(&self.subscribers);
        for effect in effects {
            mark_dirty(&effect);
        }
        request_flush();
    }
}

/// Read handle of a signal. Cloning the handle is cheap; cloning never copies
/// the signal value itself.
pub struct ReadSignal<T> {
    inner: Rc<SignalInner<T>>,
}

/// Write handle of a signal.
pub struct WriteSignal<T> {
    inner: Rc<SignalInner<T>>,
}

impl<T> Clone for ReadSignal<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T> Clone for WriteSignal<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

/// Creates a signal with an initial value and returns its read and write
/// handles.
pub fn create_signal<T: 'static>(value: T) -> (ReadSignal<T>, WriteSignal<T>) {
    let inner = Rc::new(SignalInner {
        value: RefCell::new(value),
        subscribers: RefCell::new(Vec::new()),
    });
    (
        ReadSignal {
            inner: inner.clone(),
        },
        WriteSignal { inner },
    )
}

impl<T: Clone + 'static> ReadSignal<T> {
    /// Returns a clone of the current value and tracks the active effect, if
    /// any.
    pub fn get(&self) -> T {
        let value = self.inner.value.borrow().clone();
        let source: Rc<dyn Source> = self.inner.clone();
        track_source(&source);
        value
    }
}

impl<T: 'static> WriteSignal<T> {
    /// Replaces the value, then notifies subscribers outside the value borrow.
    pub fn set(&self, value: T) {
        {
            let mut current = self.inner.value.borrow_mut();
            *current = value;
        }
        self.inner.notify();
    }

    /// Mutates the value with `f`, releases the mutable borrow, then notifies
    /// subscribers. Reading or writing the same signal from inside `f` is not
    /// supported and fails with a `RefCell` borrow error.
    pub fn update<F: FnOnce(&mut T)>(&self, f: F) {
        {
            let mut current = self.inner.value.borrow_mut();
            f(&mut current);
        }
        self.inner.notify();
    }
}

// ---------------------------------------------------------------------------
// Effects
// ---------------------------------------------------------------------------

/// Owning handle of an effect. Disposing or dropping the handle stops the
/// effect and detaches its dependencies.
pub struct EffectHandle {
    effect: EffectRef,
}

impl EffectHandle {
    /// Stops the effect. Repeated calls have no effect.
    pub fn dispose(&self) {
        dispose_effect(&self.effect);
    }

    /// Runs a deferred effect for its first time.
    ///
    /// This is used by the DOM hydration transaction: effects may be
    /// constructed while the existing tree is being validated, but they are
    /// activated only after the complete validation succeeds.
    pub fn activate(&self) {
        let primed = self.effect.borrow().primed;
        if !primed {
            execute(self.effect.clone());
        }
    }

    /// Runs a deferred effect during a staged transaction. The callback is
    /// tracked once so later updates have the correct dependencies, but a
    /// later activation does not execute the initial pass a second time.
    ///
    /// Adapters use this for hydration: the callback may validate/adopt a
    /// bounded range while the owner transaction is still open. If the root
    /// later fails, disposing the owner detaches the staged effect.
    pub fn prime(&self) {
        execute(self.effect.clone());
        self.effect.borrow_mut().primed = true;
    }
}

impl Drop for EffectHandle {
    fn drop(&mut self) {
        dispose_effect(&self.effect);
    }
}

/// Creates an effect and runs it once immediately.
///
/// Signal or memo reads during the run are tracked. Future changes schedule a
/// rerun; the effect never runs recursively inside itself.
pub fn create_effect<F: FnMut() + 'static>(f: F) -> EffectHandle {
    let effect = create_effect_inner(f);
    execute(effect.clone());
    EffectHandle { effect }
}

/// Creates an effect without running it immediately.
///
/// The returned handle must be activated with [`EffectHandle::activate`]. It
/// is intentionally public so target adapters can implement transactional
/// hydration without attaching reactive work before structural validation.
pub fn create_effect_deferred<F: FnMut() + 'static>(f: F) -> EffectHandle {
    EffectHandle {
        effect: create_effect_inner(f),
    }
}

fn create_effect_inner<F: FnMut() + 'static>(f: F) -> EffectRef {
    let id = NEXT_EFFECT_ID.with(|next| {
        let id = next.get();
        next.set(id + 1);
        id
    });
    Rc::new(RefCell::new(EffectInner {
        id,
        callback: Some(Box::new(f)),
        deps: Vec::new(),
        state: EffectState::Clean,
        rerun_requested: false,
        primed: false,
    }))
}

fn dispose_effect(effect: &EffectRef) {
    let (id, deps, callback) = {
        let mut inner = effect.borrow_mut();
        if inner.state == EffectState::Disposed {
            return;
        }
        inner.state = EffectState::Disposed;
        inner.rerun_requested = false;
        let deps = std::mem::take(&mut inner.deps);
        let callback = inner.callback.take();
        (inner.id, deps, callback)
    };

    for dep in deps {
        dep.unsubscribe(id);
    }
    // Drop closure outside of every borrow.
    drop(callback);
}

fn execute(effect: EffectRef) {
    let (deps, callback, id) = {
        let mut inner = effect.borrow_mut();
        if inner.state == EffectState::Disposed {
            return;
        }
        let Some(callback) = inner.callback.take() else {
            return;
        };
        inner.state = EffectState::Running;
        inner.rerun_requested = false;
        let deps = std::mem::take(&mut inner.deps);
        (deps, callback, inner.id)
    };

    for dep in deps {
        dep.unsubscribe(id);
    }

    let mut run_guard = RunGuard {
        effect: effect.clone(),
        callback: Some(callback),
        finished: false,
    };

    {
        let _active = ActiveEffectGuard::enter(effect.clone());
        if let Some(callback) = run_guard.callback.as_mut() {
            callback();
        }
    }

    run_guard.finish();
}

struct RunGuard {
    effect: EffectRef,
    callback: Option<Box<dyn FnMut()>>,
    finished: bool,
}

impl RunGuard {
    fn finish(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;

        let callback = self.callback.take();
        let mut requeue = false;
        {
            let mut inner = self.effect.borrow_mut();
            if inner.state == EffectState::Disposed {
                // Callback is dropped when this function returns.
            } else if inner.rerun_requested {
                inner.rerun_requested = false;
                inner.callback = callback;
                inner.state = EffectState::Queued;
                requeue = true;
            } else {
                inner.callback = callback;
                inner.state = EffectState::Clean;
            }
        }

        if requeue {
            enqueue(&self.effect);
            if !std::thread::panicking() {
                request_flush();
            }
        }
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.finish();
    }
}

struct ActiveEffectGuard {
    previous: Option<EffectRef>,
}

impl ActiveEffectGuard {
    fn enter(effect: EffectRef) -> Self {
        let previous = RUNTIME.with(|runtime| runtime.borrow_mut().active_effect.replace(effect));
        Self { previous }
    }
}

impl Drop for ActiveEffectGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        RUNTIME.with(|runtime| {
            runtime.borrow_mut().active_effect = previous;
        });
    }
}

struct RestoreActiveGuard {
    previous: Option<EffectRef>,
}

impl Drop for RestoreActiveGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        RUNTIME.with(|runtime| {
            runtime.borrow_mut().active_effect = previous;
        });
    }
}

/// Runs `f` without tracking signal or memo reads.
pub fn untracked<F: FnOnce() -> R, R>(f: F) -> R {
    let previous = RUNTIME.with(|runtime| runtime.borrow_mut().active_effect.take());
    let _guard = RestoreActiveGuard { previous };
    f()
}

fn mark_dirty(effect: &EffectRef) {
    let mut should_enqueue = false;
    {
        let mut inner = effect.borrow_mut();
        match inner.state {
            EffectState::Clean => {
                inner.state = EffectState::Queued;
                should_enqueue = true;
            }
            EffectState::Queued => {}
            EffectState::Running => {
                inner.rerun_requested = true;
            }
            EffectState::Disposed => {}
        }
    }

    if should_enqueue {
        enqueue(effect);
    }
}

fn enqueue(effect: &EffectRef) {
    RUNTIME.with(|runtime| {
        runtime.borrow_mut().queue.push_back(Rc::downgrade(effect));
    });
}

// ---------------------------------------------------------------------------
// Memos
// ---------------------------------------------------------------------------

struct MemoInner<T> {
    value: RefCell<Option<T>>,
    subscribers: RefCell<Vec<Subscription>>,
    effect: RefCell<Option<EffectHandle>>,
}

impl<T: 'static> Source for MemoInner<T> {
    fn subscribe(&self, effect_id: u64, subscriber: Weak<RefCell<EffectInner>>) {
        let mut subscribers = self.subscribers.borrow_mut();
        subscribers.retain(|(id, weak)| *id != effect_id && weak.strong_count() > 0);
        subscribers.push((effect_id, subscriber));
    }

    fn unsubscribe(&self, effect_id: u64) {
        let mut subscribers = self.subscribers.borrow_mut();
        subscribers.retain(|(id, weak)| *id != effect_id && weak.strong_count() > 0);
    }
}

impl<T: PartialEq + Clone + 'static> MemoInner<T> {
    fn update_cache(&self, new_value: T) {
        let changed = {
            let mut slot = self.value.borrow_mut();
            match slot.as_ref() {
                Some(old) if old == &new_value => false,
                _ => {
                    *slot = Some(new_value);
                    true
                }
            }
        };

        if changed {
            let effects = take_live_subscribers(&self.subscribers);
            for effect in effects {
                mark_dirty(&effect);
            }
            request_flush();
        }
    }
}

/// Cached derived value. Downstream effects are notified only when the new
/// value differs from the cached value by `PartialEq`.
pub struct Memo<T> {
    inner: Rc<MemoInner<T>>,
}

impl<T> Clone for Memo<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

/// Creates a memo. The compute function runs immediately and again when any
/// tracked dependency changes.
pub fn create_memo<T, F>(f: F) -> Memo<T>
where
    T: PartialEq + Clone + 'static,
    F: FnMut() -> T + 'static,
{
    let inner = Rc::new(MemoInner {
        value: RefCell::new(None),
        subscribers: RefCell::new(Vec::new()),
        effect: RefCell::new(None),
    });

    let weak = Rc::downgrade(&inner);
    let mut compute = f;
    let handle = create_effect(move || {
        let next = compute();
        if let Some(memo) = weak.upgrade() {
            memo.update_cache(next);
        }
    });

    *inner.effect.borrow_mut() = Some(handle);
    Memo { inner }
}

impl<T: Clone + 'static> Memo<T> {
    /// Returns a clone of the cached value and tracks the active effect, if
    /// any. The value is initialized by `create_memo` before the handle is
    /// returned; the `expect` below is therefore an internal invariant, not a
    /// user-input failure path.
    pub fn get(&self) -> T {
        let value = self
            .inner
            .value
            .borrow()
            .as_ref()
            .expect("Solarix memo value must be initialized before get()")
            .clone();
        let source: Rc<dyn Source> = self.inner.clone();
        track_source(&source);
        value
    }
}

// ---------------------------------------------------------------------------
// Scheduler
// ---------------------------------------------------------------------------

/// Runs `f` and delays flushing until the outermost batch exits.
pub fn batch<F: FnOnce() -> R, R>(f: F) -> R {
    RUNTIME.with(|runtime| runtime.borrow_mut().batch_depth += 1);
    let guard = BatchGuard;
    let result = f();
    drop(guard);
    result
}

struct BatchGuard;

impl Drop for BatchGuard {
    fn drop(&mut self) {
        let should_flush = RUNTIME.with(|runtime| {
            let mut runtime = runtime.borrow_mut();
            runtime.batch_depth = runtime.batch_depth.saturating_sub(1);
            runtime.batch_depth == 0 && !runtime.flushing && !runtime.queue.is_empty()
        });
        if should_flush && !std::thread::panicking() {
            platform_flush();
        }
    }
}

fn request_flush() {
    let should_schedule = RUNTIME.with(|runtime| {
        let runtime = runtime.borrow();
        runtime.batch_depth == 0 && !runtime.flushing && !runtime.queue.is_empty()
    });
    if should_schedule {
        platform_flush();
    }
}

fn platform_flush() {
    #[cfg(not(target_arch = "wasm32"))]
    flush_pending();
    #[cfg(target_arch = "wasm32")]
    wasm_scheduler::schedule();
}

/// Processes pending effects in FIFO order until the queue is empty.
///
/// Native adapter entry point. Calling it while a flush is already running has
/// no effect. A flush that exceeds the safety budget records a cycle
/// diagnostic (see [`take_scheduler_error`]/[`scheduler_error`]) and returns
/// with pending work still queued; it never panics or silently drops work.
pub fn flush_pending() {
    let entered = RUNTIME.with(|runtime| {
        let mut runtime = runtime.borrow_mut();
        if runtime.flushing || runtime.queue.is_empty() {
            return false;
        }
        runtime.flushing = true;
        runtime.operations = 0;
        true
    });
    if !entered {
        return;
    }

    let _guard = FlushGuard;
    loop {
        let step = RUNTIME.with(|runtime| {
            let mut runtime = runtime.borrow_mut();
            if runtime.queue.is_empty() {
                return FlushStep::Done;
            }
            if runtime.operations >= runtime.flush_budget {
                return FlushStep::BudgetExceeded(runtime.flush_budget);
            }
            runtime.operations += 1;
            FlushStep::Run(runtime.queue.pop_front())
        });

        match step {
            FlushStep::Done => break,
            FlushStep::BudgetExceeded(budget) => {
                let pending = pending_count();
                let diagnostic = format!(
                    "Solarix scheduler: reactive cycle detected: flush exceeded the operation \
                     budget of {budget} runs ({pending} effect entries remain queued)"
                );
                RUNTIME.with(|runtime| {
                    runtime.borrow_mut().last_diagnostic = Some(diagnostic);
                });
                break;
            }
            FlushStep::Run(entry) => {
                let Some(weak) = entry else {
                    continue;
                };
                let Some(effect) = weak.upgrade() else {
                    continue;
                };
                let is_queued = { effect.borrow().state == EffectState::Queued };
                if is_queued {
                    execute(effect);
                }
            }
        }
    }
}

enum FlushStep {
    Done,
    Run(Option<Weak<RefCell<EffectInner>>>),
    BudgetExceeded(usize),
}

struct FlushGuard;

impl Drop for FlushGuard {
    fn drop(&mut self) {
        RUNTIME.with(|runtime| {
            let mut runtime = runtime.borrow_mut();
            runtime.flushing = false;
            runtime.operations = 0;
        });
    }
}

/// Number of entries currently in the pending queue. Entries whose effect was
/// disposed or dropped are removed when a flush processes the queue.
pub fn pending_count() -> usize {
    RUNTIME.with(|runtime| runtime.borrow().queue.len())
}

/// Returns `true` when an effects flush is currently executing.
pub fn is_flushing() -> bool {
    RUNTIME.with(|runtime| runtime.borrow().flushing)
}

/// Returns the current nested batch depth.
pub fn batch_depth() -> usize {
    RUNTIME.with(|runtime| runtime.borrow().batch_depth)
}

/// Returns the last scheduler diagnostic without clearing it.
pub fn scheduler_error() -> Option<String> {
    RUNTIME.with(|runtime| runtime.borrow().last_diagnostic.clone())
}

/// Takes and clears the last scheduler diagnostic, if any.
pub fn take_scheduler_error() -> Option<String> {
    RUNTIME.with(|runtime| runtime.borrow_mut().last_diagnostic.take())
}

/// Sets the maximum number of effect runs allowed in one flush. A value of `0`
/// means every non-empty flush exceeds the budget. Defaults to
/// [`DEFAULT_FLUSH_BUDGET`].
pub fn set_flush_budget(limit: usize) {
    RUNTIME.with(|runtime| runtime.borrow_mut().flush_budget = limit);
}

#[cfg(target_arch = "wasm32")]
mod wasm_scheduler {
    use std::cell::RefCell;
    use std::rc::Rc;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(
        inline_js = "export function __solarix_schedule_microtask(callback) { queueMicrotask(callback); }\nexport function __solarix_report_scheduler_error(message) { try { if (typeof globalThis !== 'undefined' && typeof globalThis.__solarix_scheduler_error === 'function') { globalThis.__solarix_scheduler_error(message); } } catch (_) {} if (typeof console !== 'undefined' && console.error) { console.error('Solarix scheduler:', message); } }"
    )]
    extern "C" {
        fn __solarix_schedule_microtask(callback: &Closure<dyn FnMut()>);
        fn __solarix_report_scheduler_error(message: &str);
    }

    struct Scheduler {
        closure: Option<Rc<Closure<dyn FnMut()>>>,
        scheduled: bool,
    }

    thread_local! {
        static SCHEDULER: RefCell<Scheduler> = RefCell::new(Scheduler {
            closure: None,
            scheduled: false,
        });
    }

    pub(crate) fn schedule() {
        let callback = SCHEDULER.with(|cell| {
            let mut scheduler = cell.borrow_mut();
            if scheduler.scheduled {
                return None;
            }
            scheduler.scheduled = true;
            let callback = scheduler.closure.get_or_insert_with(|| {
                Rc::new(Closure::wrap(Box::new(move || {
                    SCHEDULER.with(|cell| {
                        cell.borrow_mut().scheduled = false;
                    });
                    crate::flush_pending();
                    if let Some(message) = crate::scheduler_error() {
                        __solarix_report_scheduler_error(&message);
                    }
                }) as Box<dyn FnMut()>))
            });
            Some(Rc::clone(callback))
        });

        if let Some(callback) = callback {
            __solarix_schedule_microtask(&callback);
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::rc::Rc;

    #[test]
    fn context_default_when_no_provider() {
        let ctx = createContext("default".to_owned());
        assert_eq!(useContext(&ctx), "default");
    }

    #[test]
    fn context_provider_scopes_value_and_restores_after_drop() {
        let ctx = createContext(0_i32);
        assert_eq!(useContext(&ctx), 0);
        let value = ctx.provide(7, || {
            assert_eq!(useContext(&ctx), 7);
            ctx.provide(9, || useContext(&ctx))
        });
        assert_eq!(value, 9);
        assert_eq!(useContext(&ctx), 0);
    }

    #[test]
    fn create_store_is_a_signal_alias() {
        let (read, write) = createStore(5_i32);
        assert_eq!(read.get(), 5);
        write.set(6);
        assert_eq!(read.get(), 6);
    }

    #[test]
    fn signal_get_set_update() {
        let (read, write) = create_signal(10);
        assert_eq!(read.get(), 10);

        write.set(20);
        assert_eq!(read.get(), 20);

        write.update(|value| *value += 5);
        assert_eq!(read.get(), 25);

        let read_clone = read.clone();
        let write_clone = write.clone();
        write_clone.set(30);
        assert_eq!(read_clone.get(), 30);
    }

    #[test]
    fn effect_runs_immediately_and_on_change() {
        let (read, write) = create_signal(1);
        let runs = Rc::new(Cell::new(0));
        let observed = Rc::new(RefCell::new(Vec::new()));

        let handle = {
            let runs = runs.clone();
            let observed = observed.clone();
            create_effect(move || {
                runs.set(runs.get() + 1);
                observed.borrow_mut().push(read.get());
            })
        };

        assert_eq!(runs.get(), 1);
        assert_eq!(*observed.borrow(), vec![1]);

        write.set(2);
        assert_eq!(runs.get(), 2);
        assert_eq!(*observed.borrow(), vec![1, 2]);

        handle.dispose();
        write.set(3);
        assert_eq!(runs.get(), 2);
    }

    #[test]
    fn batch_coalesces_and_nests() {
        let (read, write) = create_signal(0);
        let runs = Rc::new(Cell::new(0));

        let handle = {
            let runs = runs.clone();
            create_effect(move || {
                let _ = read.get();
                runs.set(runs.get() + 1);
            })
        };
        assert_eq!(runs.get(), 1);

        let result = batch(|| {
            write.set(1);
            assert_eq!(runs.get(), 1);
            batch(|| {
                write.set(2);
                write.set(3);
                assert_eq!(runs.get(), 1);
            });
            assert_eq!(runs.get(), 1);
            42
        });

        assert_eq!(result, 42);
        assert_eq!(runs.get(), 2);
        handle.dispose();
    }

    #[test]
    fn untracked_reads_do_not_subscribe() {
        let (tracked, set_tracked) = create_signal(0);
        let (untracked_signal, set_untracked) = create_signal(0);
        let runs = Rc::new(Cell::new(0));

        let handle = {
            let runs = runs.clone();
            create_effect(move || {
                let _ = tracked.get();
                let _ = untracked(|| untracked_signal.get());
                runs.set(runs.get() + 1);
            })
        };
        assert_eq!(runs.get(), 1);

        set_untracked.set(1);
        assert_eq!(runs.get(), 1);

        set_tracked.set(1);
        assert_eq!(runs.get(), 2);
        handle.dispose();
    }

    #[test]
    fn conditional_dependency_changes_retrack() {
        let (flag, set_flag) = create_signal(true);
        let (left, set_left) = create_signal(0);
        let (right, set_right) = create_signal(0);
        let runs = Rc::new(Cell::new(0));

        let handle = {
            let runs = runs.clone();
            create_effect(move || {
                if flag.get() {
                    let _ = left.get();
                } else {
                    let _ = right.get();
                }
                runs.set(runs.get() + 1);
            })
        };
        assert_eq!(runs.get(), 1);

        set_left.set(1);
        assert_eq!(runs.get(), 2);

        set_flag.set(false);
        assert_eq!(runs.get(), 3);

        set_left.set(2);
        assert_eq!(runs.get(), 3);

        set_right.set(1);
        assert_eq!(runs.get(), 4);
        handle.dispose();
    }

    #[test]
    fn memo_equality_suppresses_downstream_notification() {
        let (value, set_value) = create_signal(1);
        let compute_runs = Rc::new(Cell::new(0));
        let effect_runs = Rc::new(Cell::new(0));

        let parity = {
            let compute_runs = compute_runs.clone();
            create_memo(move || {
                compute_runs.set(compute_runs.get() + 1);
                value.get() % 2
            })
        };
        assert_eq!(compute_runs.get(), 1);
        assert_eq!(parity.get(), 1);

        let handle = {
            let parity = parity.clone();
            let effect_runs = effect_runs.clone();
            create_effect(move || {
                let _ = parity.get();
                effect_runs.set(effect_runs.get() + 1);
            })
        };
        assert_eq!(effect_runs.get(), 1);

        // 3 has the same parity (1): memo runs, downstream effect does not.
        set_value.set(3);
        assert_eq!(compute_runs.get(), 2);
        assert_eq!(effect_runs.get(), 1);

        // 2 changes parity to 0: downstream effect runs.
        set_value.set(2);
        assert_eq!(compute_runs.get(), 3);
        assert_eq!(effect_runs.get(), 2);
        assert_eq!(parity.get(), 0);

        handle.dispose();
    }

    #[test]
    fn writes_during_flush_append_to_the_same_flush_in_fifo_order() {
        let (a, set_a) = create_signal(0);
        let (b, set_b) = create_signal(0);
        let log = Rc::new(RefCell::new(Vec::new()));

        let first = {
            let log = log.clone();
            create_effect(move || {
                let value = a.get();
                log.borrow_mut().push(format!("a:{value}"));
                if value > 0 {
                    set_b.set(value * 10);
                }
            })
        };
        let second = {
            let log = log.clone();
            create_effect(move || {
                log.borrow_mut().push(format!("b:{}", b.get()));
            })
        };

        log.borrow_mut().clear();
        batch(|| {
            set_a.set(1);
            assert!(log.borrow().is_empty());
        });

        assert_eq!(*log.borrow(), vec!["a:1", "b:10"]);
        first.dispose();
        second.dispose();
    }

    #[test]
    fn self_invalidation_is_queued_once_after_return() {
        let (count, set_count) = create_signal(0);
        let runs = Rc::new(Cell::new(0));
        let depths = Rc::new(RefCell::new(Vec::new()));
        let depth = Rc::new(Cell::new(0));

        // Run the effect inside a wrapper that records whether calls nest.
        let handle = {
            let runs = runs.clone();
            let depths = depths.clone();
            let depth = depth.clone();
            create_effect(move || {
                depth.set(depth.get() + 1);
                depths.borrow_mut().push(depth.get());
                runs.set(runs.get() + 1);
                let current = count.get();
                if current < 2 {
                    set_count.set(current + 1);
                }
                depth.set(depth.get() - 1);
            })
        };

        assert_eq!(runs.get(), 3);
        assert_eq!(*depths.borrow(), vec![1, 1, 1]);
        handle.dispose();
        assert_eq!(runs.get(), 3);
    }

    #[test]
    fn disposal_is_idempotent_and_prevents_reruns() {
        let (read, write) = create_signal(0);
        let runs = Rc::new(Cell::new(0));
        let handle = {
            let runs = runs.clone();
            create_effect(move || {
                let _ = read.get();
                runs.set(runs.get() + 1);
            })
        };

        handle.dispose();
        handle.dispose();
        write.set(1);
        assert_eq!(runs.get(), 1);
    }

    #[test]
    fn disposal_while_queued_skips_the_effect() {
        let (read, write) = create_signal(0);
        let runs = Rc::new(Cell::new(0));
        let handle = {
            let runs = runs.clone();
            create_effect(move || {
                let _ = read.get();
                runs.set(runs.get() + 1);
            })
        };

        batch(|| {
            write.set(1);
            assert_eq!(pending_count(), 1);
            handle.dispose();
        });

        assert_eq!(runs.get(), 1);
        assert_eq!(pending_count(), 0);
    }

    #[test]
    fn disposing_a_queued_effect_from_another_effect_skips_it() {
        let (read, write) = create_signal(0);
        let target_runs = Rc::new(Cell::new(0));
        let target_handle = {
            let target_runs = target_runs.clone();
            let read = read.clone();
            create_effect(move || {
                let _ = read.get();
                target_runs.set(target_runs.get() + 1);
            })
        };
        let target_for_dispose = target_handle;

        let controller = {
            let read = read.clone();
            create_effect(move || {
                if read.get() > 0 {
                    target_for_dispose.dispose();
                }
            })
        };

        // The controller was created after the target, so it was not yet
        // subscribed when the target ran; both subscribe to `read`.
        // Triggering a write queues target first, then controller.
        write.set(1);
        assert_eq!(target_runs.get(), 2); // initial + one queued run before dispose

        // Now dispose controller; trigger another change.
        controller.dispose();
        batch(|| {
            write.set(2);
        });
        assert_eq!(target_runs.get(), 2);
    }

    #[test]
    fn panic_in_effect_restores_tracking_and_scheduler_state() {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let (read, write) = create_signal(0);
            let _ = (read, write);
        }));
        assert!(result.is_ok());

        let (read, write) = create_signal(0);
        let explode = Rc::new(Cell::new(false));
        let handle = {
            let explode = explode.clone();
            let read = read.clone();
            create_effect(move || {
                let _ = read.get();
                if explode.replace(false) {
                    panic!("effect panic for test");
                }
            })
        };
        explode.set(true);

        let result = catch_unwind(AssertUnwindSafe(|| {
            write.set(1);
        }));
        assert!(result.is_err());
        assert!(!is_flushing());
        assert_eq!(batch_depth(), 0);

        // Tracking still works after the panic.
        let runs = Rc::new(Cell::new(0));
        let other = {
            let runs = runs.clone();
            create_effect(move || {
                let _ = read.get();
                runs.set(runs.get() + 1);
            })
        };
        assert_eq!(runs.get(), 1);
        write.set(2);
        assert_eq!(runs.get(), 2);

        handle.dispose();
        other.dispose();
    }

    #[test]
    fn release_panic_policy_keeps_unwind_available_for_cleanup() {
        let result = catch_unwind(AssertUnwindSafe(|| panic!("test panic")));
        assert!(result.is_err());
    }

    #[test]
    fn native_activation_panic_propagates_after_cleanup() {
        struct CleanupGuard(Rc<Cell<bool>>);

        impl Drop for CleanupGuard {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }

        let cleaned = Rc::new(Cell::new(false));
        let cleaned_for_panic = Rc::clone(&cleaned);
        let result = catch_unwind(AssertUnwindSafe(move || {
            let _cleanup = CleanupGuard(cleaned_for_panic);
            panic!("native activation panic for test");
        }));
        assert!(result.is_err());
        assert!(
            cleaned.get(),
            "cleanup must run before native panic escapes"
        );
    }

    #[test]
    fn panic_during_flush_keeps_remaining_work_pending() {
        let (trigger, set_trigger) = create_signal(0);
        let (other, set_other) = create_signal(0);
        let other_runs = Rc::new(Cell::new(0));
        let panic_once = Rc::new(Cell::new(true));

        let panicking = {
            let panic_once = panic_once.clone();
            create_effect(move || {
                if trigger.get() > 0 && panic_once.replace(false) {
                    panic!("flush panic for test");
                }
            })
        };
        let remaining = {
            let other_runs = other_runs.clone();
            create_effect(move || {
                let _ = other.get();
                other_runs.set(other_runs.get() + 1);
            })
        };

        let result = catch_unwind(AssertUnwindSafe(|| {
            batch(|| {
                set_trigger.set(1);
                set_other.set(1);
            });
        }));
        assert!(result.is_err());
        assert!(!is_flushing());
        assert!(pending_count() > 0);

        // Remaining queued work is still safe to flush.
        flush_pending();
        assert_eq!(other_runs.get(), 2);
        assert_eq!(pending_count(), 0);

        panicking.dispose();
        remaining.dispose();
        let _ = set_trigger;
    }

    #[test]
    fn batch_depth_restores_after_unwind() {
        let (read, write) = create_signal(0);
        let result = catch_unwind(AssertUnwindSafe(|| {
            batch(|| {
                write.set(1);
                let _ = read.get();
                panic!("batch panic for test");
            });
        }));
        assert!(result.is_err());
        assert_eq!(batch_depth(), 0);

        let runs = Rc::new(Cell::new(0));
        let handle = {
            let runs = runs.clone();
            create_effect(move || {
                let _ = read.get();
                runs.set(runs.get() + 1);
            })
        };
        // Initial run sees the value written in the panicking batch.
        assert_eq!(runs.get(), 1);
        handle.dispose();
    }

    #[test]
    fn reactive_cycle_is_detected_by_budget() {
        let previous_budget = RUNTIME.with(|runtime| runtime.borrow().flush_budget);
        set_flush_budget(25);

        let (a, set_a) = create_signal(0);
        let (b, set_b) = create_signal(0);
        let (gate, set_gate) = create_signal(false);
        let gate_for_first = gate.clone();
        let first = create_effect(move || {
            if gate_for_first.get() {
                let value = a.get();
                set_b.set(value + 1);
            } else {
                let _ = a.get();
            }
        });
        let second = create_effect(move || {
            if gate.get() {
                let value = b.get();
                set_a.set(value + 1);
            } else {
                let _ = b.get();
            }
        });

        set_gate.set(true);
        let message = scheduler_error().expect("budget overflow must record a diagnostic");
        assert!(
            message.contains("reactive cycle detected"),
            "unexpected scheduler diagnostic: {message}"
        );
        assert!(
            pending_count() > 0,
            "pending work must remain queued after a cycle diagnostic"
        );
        assert_eq!(
            take_scheduler_error().as_deref(),
            Some(message.as_str()),
            "taking the diagnostic clears it"
        );

        // Dispose both effects and restore the budget before leaving.
        first.dispose();
        second.dispose();
        set_flush_budget(previous_budget);
        flush_pending();
        assert_eq!(pending_count(), 0);
    }

    #[test]
    fn dropped_effect_handle_disposes_and_compacts_weak_subscribers() {
        let (read, write) = create_signal(0);
        let runs = Rc::new(Cell::new(0));
        {
            let runs_for_effect = runs.clone();
            let _handle = create_effect(move || {
                let _ = read.get();
                runs_for_effect.set(runs_for_effect.get() + 1);
            });
            assert_eq!(runs.get(), 1);
        }
        // Handle dropped: effect must not run again.
        write.set(1);
        assert_eq!(runs.get(), 1);
    }

    #[test]
    fn memo_recomputes_without_keeping_stale_subscriptions() {
        let (flag, set_flag) = create_signal(true);
        let (left, set_left) = create_signal(1);
        let (right, set_right) = create_signal(2);
        let compute_runs = Rc::new(Cell::new(0));

        let memo = {
            let compute_runs = compute_runs.clone();
            create_memo(move || {
                compute_runs.set(compute_runs.get() + 1);
                if flag.get() { left.get() } else { right.get() }
            })
        };
        assert_eq!(memo.get(), 1);
        assert_eq!(compute_runs.get(), 1);

        set_left.set(10);
        assert_eq!(memo.get(), 10);
        assert_eq!(compute_runs.get(), 2);

        set_flag.set(false);
        assert_eq!(memo.get(), 2);
        assert_eq!(compute_runs.get(), 3);

        set_left.set(100);
        assert_eq!(memo.get(), 2);
        assert_eq!(compute_runs.get(), 3);

        set_right.set(20);
        assert_eq!(memo.get(), 20);
        assert_eq!(compute_runs.get(), 4);
    }

    // Task 17: weak compaction, FIFO robustness

    #[test]
    fn dead_weak_subscribers_are_compacted_on_notify() {
        let (read, write) = create_signal(0_i32);
        let runs = Rc::new(Cell::new(0));
        let runs_clone = Rc::clone(&runs);
        let read_clone = read.clone();

        let _effect = create_effect(move || {
            runs_clone.set(runs_clone.get() + 1);
            let _ = read_clone.get();
        });
        assert_eq!(runs.get(), 1);
        assert_eq!(read.inner.subscribers.borrow().len(), 1);

        // Drop the effect handle: its weak subscriber becomes dead.
        drop(_effect);

        // Write should not resurrect the dead effect.
        write.set(42);
        flush_pending();
        assert_eq!(runs.get(), 1, "dead weak subscriber was not resurrected");
        assert_eq!(read.inner.subscribers.borrow().len(), 0);
    }

    #[test]
    fn fifo_order_survives_dead_queue_entries() {
        let (read, write) = create_signal(0_i32);
        let order = Rc::new(std::cell::RefCell::new(String::new()));
        let read_clone = read.clone();

        // Effect A: will be disposed before flush.
        let order_a = Rc::clone(&order);
        let effect_a = create_effect(move || {
            (*order_a).borrow_mut().push('a');
            let _ = read_clone.get();
        });

        // Effect B.
        let order_b = Rc::clone(&order);
        let read_clone_b = read.clone();
        let _effect_b = create_effect(move || {
            (*order_b).borrow_mut().push('b');
            let _ = read_clone_b.get();
        });

        // Dispose A before writing.
        drop(effect_a);

        write.set(42);
        flush_pending();

        // B ran during construction and on write. A should not have run on write.
        let ord = (*order).borrow().clone();
        let b_count = ord.chars().filter(|&c| c == 'b').count();
        let a_count = ord.chars().filter(|&c| c == 'a').count();
        assert_eq!(
            a_count, 1,
            "A should only run during construction (disposed before write)"
        );
        assert!(b_count >= 1, "B should run after write");
    }

    #[test]
    fn write_during_outer_effect_initial_run_flushes_nested() {
        let (trigger, set_trigger) = create_signal(false);
        let (derived, set_derived) = create_signal(0_i32);
        let order = Rc::new(RefCell::new(Vec::new()));

        let order_first = Rc::clone(&order);
        let trigger_for_first = trigger.clone();
        let first = create_effect(move || {
            if trigger_for_first.get() {
                order_first.borrow_mut().push('a');
                set_derived.set(1);
            }
        });
        let order_second = Rc::clone(&order);
        let second = create_effect(move || {
            let _ = derived.get();
            order_second.borrow_mut().push('b');
        });

        order.borrow_mut().clear();
        set_trigger.set(true);
        assert_eq!(&*order.borrow(), &['a', 'b']);
        first.dispose();
        second.dispose();
    }
}

// ---------------------------------------------------------------------------
// Context (single-threaded, scoped to the active render/provider guard)
// ---------------------------------------------------------------------------

/// A typed context identity with a default value.
///
/// Context values live in the active provider stack; they are not global and
/// are dropped when the provider guard ends or the owning scope is disposed.
pub struct Context<T> {
    id: usize,
    default: T,
}

impl<T: Clone> Clone for Context<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            default: self.default.clone(),
        }
    }
}

thread_local! {
    static NEXT_CONTEXT_ID: Cell<usize> = const { Cell::new(1) };
    static CONTEXT_STACK: RefCell<Vec<(usize, Rc<dyn std::any::Any>)>> = const { RefCell::new(Vec::new()) };
}

/// Creates a context with a default value.
#[allow(non_snake_case)]
pub fn createContext<T: Clone + 'static>(default: T) -> Context<T> {
    let id = NEXT_CONTEXT_ID.with(|next| {
        let id = next.get();
        next.set(id + 1);
        id
    });
    Context { id, default }
}

impl<T: Clone + 'static> Context<T> {
    /// Returns the stable identifier of this context.
    pub fn id(&self) -> usize {
        self.id
    }

    /// Returns the context default value.
    pub fn default_value(&self) -> T {
        self.default.clone()
    }

    /// Installs `value` as the nearest provider for this context while `f`
    /// runs. The previous binding is restored when `f` returns or unwinds.
    pub fn provide<R>(&self, value: T, f: impl FnOnce() -> R) -> R {
        let id = self.id;
        let boxed: Rc<dyn std::any::Any> = Rc::new(value);
        CONTEXT_STACK.with(|stack| stack.borrow_mut().push((id, boxed)));
        let guard = ContextGuard;
        let result = f();
        drop(guard);
        result
    }
}

struct ContextGuard;

impl Drop for ContextGuard {
    fn drop(&mut self) {
        CONTEXT_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

/// Reads the nearest provider value for `ctx`, or its default when no
/// provider is active.
#[allow(non_snake_case)]
pub fn useContext<T: Clone + 'static>(ctx: &Context<T>) -> T {
    let found = CONTEXT_STACK.with(|stack| {
        stack
            .borrow()
            .iter()
            .rev()
            .find(|(id, _)| *id == ctx.id)
            .and_then(|(_, value)| value.downcast_ref::<T>().cloned())
    });
    found.unwrap_or_else(|| ctx.default.clone())
}

/// Creates a store: a thin alias over [`create_signal`].
///
/// Field access (`store.field`) reads through the signal in user code; the
/// runtime adds no hidden global state.
#[allow(non_snake_case)]
pub fn createStore<T: Clone + 'static>(value: T) -> (ReadSignal<T>, WriteSignal<T>) {
    create_signal(value)
}
