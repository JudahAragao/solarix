use std::cell::Cell;
use std::rc::Rc;

use solarix_reactivity::{
    DEFAULT_FLUSH_BUDGET, create_effect, create_signal, flush_pending, is_flushing, pending_count,
    set_flush_budget, take_scheduler_error,
};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

/// Effect runs during construction and once after write+flush.
#[wasm_bindgen_test]
fn effect_runs_on_construction_and_after_write() {
    let (read, write) = create_signal(0_i32);
    let runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let runs_clone = std::rc::Rc::clone(&runs);
    let read_clone = read.clone();

    let _effect = create_effect(move || {
        runs_clone.set(runs_clone.get() + 1);
        let _ = read_clone.get();
    });

    // Effect ran once during construction.
    assert_eq!(runs.get(), 1, "effect ran once during construction");

    // Write and flush - effect should re-run once.
    write.set(42);
    flush_pending();
    assert_eq!(runs.get(), 2, "effect ran once after write+flush");
    assert_eq!(read.get(), 42, "read should see 42");
}

async fn next_microtask() {
    let promise = js_sys::Promise::resolve(&JsValue::UNDEFINED);
    JsFuture::from(promise).await.expect("microtask");
}

#[wasm_bindgen_test(async)]
async fn multiple_writes_schedule_one_microtask_and_one_rerun() {
    let (read, write) = create_signal(0_i32);
    let runs = Rc::new(Cell::new(0));
    let runs_for_effect = Rc::clone(&runs);
    let read_for_effect = read.clone();
    let effect = create_effect(move || {
        let _ = read_for_effect.get();
        runs_for_effect.set(runs_for_effect.get() + 1);
    });

    write.set(1);
    write.set(2);
    write.set(3);
    assert_eq!(pending_count(), 1, "writes must coalesce in the queue");
    assert_eq!(runs.get(), 1, "WASM writes flush in a later microtask");
    next_microtask().await;
    assert_eq!(runs.get(), 2);
    effect.dispose();
}

#[wasm_bindgen_test(async)]
async fn write_during_wasm_flush_drains_without_nested_microtask() {
    let (first, set_first) = create_signal(false);
    let (second, set_second) = create_signal(0_i32);
    let runs = Rc::new(Cell::new(0));
    let runs_for_effect = Rc::clone(&runs);
    let first_for_effect = first.clone();
    let second_for_effect = second.clone();
    let effect = create_effect(move || {
        if first_for_effect.get() && second_for_effect.get() == 0 {
            assert!(is_flushing());
            set_second.set(second_for_effect.get() + 1);
        }
        runs_for_effect.set(runs_for_effect.get() + 1);
    });

    set_first.set(true);
    next_microtask().await;
    assert_eq!(
        runs.get(),
        3,
        "the invalidation ran in the same outer flush"
    );
    assert_eq!(second.get(), 1);
    assert_eq!(pending_count(), 0);
    effect.dispose();
}

#[wasm_bindgen_test(async)]
async fn wasm_scheduler_reports_cycle_without_panicking() {
    set_flush_budget(10);
    let (a, set_a) = create_signal(0);
    let (b, set_b) = create_signal(0);
    let (gate, set_gate) = create_signal(false);
    let gate_for_first = gate.clone();
    let first = create_effect(move || {
        if gate_for_first.get() {
            set_b.set(a.get() + 1);
        } else {
            let _ = a.get();
        }
    });
    let gate_for_second = gate.clone();
    let second = create_effect(move || {
        if gate_for_second.get() {
            set_a.set(b.get() + 1);
        } else {
            let _ = b.get();
        }
    });
    set_gate.set(true);
    next_microtask().await;
    let error = take_scheduler_error().expect("cycle diagnostic must be recorded");
    assert!(error.contains("reactive cycle detected"), "{error}");
    assert!(pending_count() > 0, "pending work must remain queued");
    first.dispose();
    second.dispose();
    set_flush_budget(DEFAULT_FLUSH_BUDGET);
    flush_pending();
    assert_eq!(pending_count(), 0);
}

#[wasm_bindgen_test(async)]
async fn wasm_scheduler_does_not_leave_a_pending_microtask_after_flush() {
    let (read, write) = create_signal(0_i32);
    let effect = create_effect(move || {
        let _ = read.get();
    });
    write.set(1);
    next_microtask().await;
    assert_eq!(pending_count(), 0);
    effect.dispose();
}
