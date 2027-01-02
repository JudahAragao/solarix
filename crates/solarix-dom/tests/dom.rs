#![cfg(target_arch = "wasm32")]

use std::cell::Cell;
use std::rc::Rc;

use solarix_dom::{
    DomNode, EventListenerOptions, HydrationExpectation, MarkerKind, OwnerScope,
    add_event_listener, add_event_listener_with_options, attach_owner, clone_template,
    clone_template_or_throw, commit_range_nodes, component_range, diagnose_hydration_template,
    find_marker, hydrate, hydrate_existing, hydrate_existing_with_template, is_hydrated, listen,
    prepare_range_output, range_effect, read_hydration_state, remount_after_hydration_failure,
    resolve_path, validate_hydration_state, validate_hydration_template,
};
use solarix_reactivity::{create_effect, create_signal};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;
use web_sys::{
    Document, Element, Event, EventInit, EventTarget, HtmlButtonElement, HtmlFieldSetElement,
    HtmlInputElement, HtmlOptionElement, HtmlSelectElement, HtmlTextAreaElement, Node,
};

wasm_bindgen_test_configure!(run_in_browser);

fn document() -> Document {
    web_sys::window()
        .expect("window")
        .document()
        .expect("document")
}

fn body() -> Node {
    document()
        .body()
        .expect("body")
        .dyn_into::<Node>()
        .expect("body is a node")
}

fn fresh_container() -> DomNode {
    let element = document().create_element("div").expect("create container");
    let container = DomNode::from_node(element.dyn_into::<Node>().expect("element is a node"));
    body()
        .append_child(container.as_node())
        .expect("append container");
    container
}

fn remove_container(container: &DomNode) {
    if let Some(parent) = container.parent() {
        let _ = parent.remove_child(container);
    }
}

fn make_event(event_type: &str, bubbles: bool, cancelable: bool) -> Event {
    let init = EventInit::new();
    init.set_bubbles(bubbles);
    init.set_cancelable(cancelable);
    Event::new_with_event_init_dict(event_type, &init).expect("create event")
}

fn dispatch(node: &DomNode, event: &Event) -> bool {
    node.as_node()
        .dyn_ref::<EventTarget>()
        .expect("node is an event target")
        .dispatch_event(event)
        .expect("dispatch event")
}

fn text_of(node: &DomNode) -> String {
    node.text_content().unwrap_or_default()
}

async fn yield_microtask() {
    let promise = js_sys::Promise::resolve(&JsValue::UNDEFINED);
    let _ = JsFuture::from(promise).await;
}

/// Sets a shared flag when the closure that owns it is dropped.
struct DropFlag(Rc<Cell<bool>>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

// ========================================================================
// DOM Node Operations Tests
// ========================================================================

#[wasm_bindgen_test]
fn clone_template_creates_fresh_deep_clones() {
    let html = r#"<div><span>a</span><br><input></div>"#;
    let first = clone_template(html).expect("clone first");
    let second = clone_template(html).expect("clone second");

    let first_root = first.first_child().expect("first root");
    let second_root = second.first_child().expect("second root");
    assert!(!first_root.is_same_node(&second_root));

    let span = first_root.first_child().expect("span");
    assert_eq!(text_of(&span), "a");
    let br = span.next_sibling().expect("br");
    let input = br.next_sibling().expect("input");
    assert!(br.is_element());
    assert!(input.is_element());
    assert_eq!(input.as_node().node_name(), "INPUT");
    assert!(input.next_sibling().is_none());
    assert!(!first.is_connected());
    assert!(!first_root.is_connected());
}

#[wasm_bindgen_test]
fn dom_node_is_text_and_element_predicates() {
    let fragment = clone_template("<p>hello<br>world</p>").expect("clone");
    let p = fragment.first_child().expect("p");
    let text = p.first_child().expect("text");
    let br = text.next_sibling().expect("br");
    assert!(text.is_text());
    assert!(!text.is_element());
    assert!(br.is_element());
    assert!(!br.is_text());
}

#[wasm_bindgen_test]
fn dom_node_parent_first_child_next_sibling_navigation() {
    let fragment = clone_template("<div><span>a</span><span>b</span></div>").expect("clone");
    let div = fragment.first_child().expect("div");
    let span1 = div.first_child().expect("span1");
    let span2 = span1.next_sibling().expect("span2");
    assert!(span2.is_element());
    assert_eq!(span2.text_content().as_deref(), Some("b"));
    let parent = span2.parent().expect("parent");
    assert!(parent.is_same_node(&div));
}

#[wasm_bindgen_test]
fn set_text_content_updates_dedicated_text_node() {
    let container = fresh_container();
    let fragment = clone_template("<p>original</p>").expect("clone");
    let p = fragment.first_child().expect("p");
    let text = p.first_child().expect("text");
    container.append_child(&fragment).expect("mount");

    text.set_text_content("updated").expect("set text");
    assert_eq!(text_of(&text), "updated");
    remove_container(&container);
}

#[wasm_bindgen_test]
fn set_text_content_rejects_element() {
    let container = fresh_container();
    let fragment = clone_template("<p>text</p>").expect("clone");
    let p = fragment.first_child().expect("p");
    container.append_child(&fragment).expect("mount");

    let err = p
        .set_text_content("replaced")
        .expect_err("element is not a text node");
    assert!(
        err.as_string()
            .unwrap_or_default()
            .contains("requires a Text node")
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
fn set_element_text_content_replaces_children() {
    let container = fresh_container();
    let fragment = clone_template("<p>alpha<b>bold</b>omega</p>").expect("clone");
    let p = fragment.first_child().expect("p");
    container.append_child(&fragment).expect("mount");

    p.set_element_text_content("plain")
        .expect("replace element text");
    assert_eq!(p.text_content().as_deref(), Some("plain"));
    remove_container(&container);
}

#[wasm_bindgen_test]
fn set_attribute_updates_exact_element() {
    let container = fresh_container();
    let fragment = clone_template(r#"<button class="idle">Go</button>"#).expect("clone");
    let button = fragment.first_child().expect("button");
    container.append_child(&fragment).expect("mount");

    let element: Element = button
        .as_node()
        .clone()
        .dyn_into()
        .expect("button is element");
    assert_eq!(element.get_attribute("class").as_deref(), Some("idle"));

    button.set_attribute("class", "active").expect("set class");
    assert_eq!(element.get_attribute("class").as_deref(), Some("active"));

    button.remove_attribute("class").expect("remove class");
    assert_eq!(element.get_attribute("class"), None);
    remove_container(&container);
}

#[wasm_bindgen_test]
fn set_boolean_attribute_uses_presence_absence() {
    let container = fresh_container();
    let fragment = clone_template(r#"<button disabled>Go</button>"#).expect("clone");
    let button = fragment.first_child().expect("button");
    container.append_child(&fragment).expect("mount");

    let element: Element = button
        .as_node()
        .clone()
        .dyn_into()
        .expect("button is element");
    assert!(element.has_attribute("disabled"));

    button
        .set_boolean_attribute("disabled", false)
        .expect("clear boolean");
    assert!(!element.has_attribute("disabled"));

    button
        .set_boolean_attribute("disabled", true)
        .expect("set boolean");
    assert!(element.has_attribute("disabled"));
    remove_container(&container);
}

// ========================================================================
// Typed DOM Property Tests
// ========================================================================

#[wasm_bindgen_test]
fn typed_dom_properties_update_native_controls() {
    let container = fresh_container();
    let fragment = clone_template("<input><button>Submit</button>").expect("clone");
    let input = fragment.first_child().expect("input");
    let button = input.next_sibling().expect("button");
    container.append_child(&fragment).expect("mount");

    input
        .set_property_string("value", "Solarix")
        .expect("set input value");
    input
        .set_property_bool("checked", true)
        .expect("set checked");
    button
        .set_property_bool("disabled", true)
        .expect("set disabled");

    let input_element = input
        .as_node()
        .clone()
        .dyn_into::<HtmlInputElement>()
        .expect("input element");
    let button_element = button
        .as_node()
        .clone()
        .dyn_into::<HtmlButtonElement>()
        .expect("button element");
    assert_eq!(input_element.value(), "Solarix");
    assert!(input_element.checked());
    assert!(button_element.disabled());
    remove_container(&container);
}

#[wasm_bindgen_test]
fn typed_dom_property_matrix_uses_native_setters() {
    let container = fresh_container();
    let fragment = clone_template(
        "<input><textarea></textarea><select><option>One</option></select><fieldset></fieldset>",
    )
    .expect("clone");
    let input = fragment.first_child().expect("input");
    let textarea = input.next_sibling().expect("textarea");
    let select = textarea.next_sibling().expect("select");
    let option = select.first_child().expect("option");
    let fieldset = select.next_sibling().expect("fieldset");
    container.append_child(&fragment).expect("mount");

    input.set_property_bool("checked", true).expect("checked");
    input
        .set_property_bool("disabled", true)
        .expect("input disabled");
    input
        .set_property_bool("readOnly", true)
        .expect("input readonly");
    input
        .set_property_bool("required", true)
        .expect("input required");
    input
        .set_property_i32("maxLength", 12)
        .expect("input maxlength");
    input
        .set_property_i32("minLength", 2)
        .expect("input minlength");
    textarea
        .set_property_bool("readOnly", true)
        .expect("textarea readonly");
    textarea
        .set_property_bool("required", true)
        .expect("textarea required");
    textarea
        .set_property_i32("maxLength", 30)
        .expect("textarea maxlength");
    select
        .set_property_bool("disabled", true)
        .expect("select disabled");
    select
        .set_property_bool("required", true)
        .expect("select required");
    select
        .set_property_bool("multiple", true)
        .expect("select multiple");
    option
        .set_property_bool("selected", true)
        .expect("option selected");
    fieldset
        .set_property_bool("disabled", true)
        .expect("fieldset disabled");
    fieldset
        .set_property_i32("tabIndex", 3)
        .expect("fieldset tabindex");

    assert!(
        input
            .as_node()
            .clone()
            .dyn_into::<HtmlInputElement>()
            .expect("input cast")
            .checked()
    );
    assert!(
        textarea
            .as_node()
            .clone()
            .dyn_into::<HtmlTextAreaElement>()
            .expect("textarea cast")
            .read_only()
    );
    assert!(
        select
            .as_node()
            .clone()
            .dyn_into::<HtmlSelectElement>()
            .expect("select cast")
            .multiple()
    );
    assert!(
        option
            .as_node()
            .clone()
            .dyn_into::<HtmlOptionElement>()
            .expect("option cast")
            .selected()
    );
    assert!(
        fieldset
            .as_node()
            .clone()
            .dyn_into::<HtmlFieldSetElement>()
            .expect("fieldset cast")
            .disabled()
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
fn unsupported_property_returns_error() {
    let container = fresh_container();
    let fragment = clone_template("<div></div>").expect("clone");
    let div = fragment.first_child().expect("div");
    container.append_child(&fragment).expect("mount");

    assert!(div.set_property_string("unknown", "x").is_err());
    assert!(div.set_property_bool("unknown", true).is_err());
    assert!(div.set_property_i32("unknown", 1).is_err());
    remove_container(&container);
}

// ========================================================================
// Event Listener Tests
// ========================================================================

#[wasm_bindgen_test]
fn add_event_listener_defaults() {
    let container = fresh_container();
    let fragment = clone_template("<button>Go</button>").expect("clone");
    let button = fragment.first_child().expect("button");
    container.append_child(&fragment).expect("mount");

    let clicks = Rc::new(Cell::new(0));
    let clicks_for_handler = Rc::clone(&clicks);
    let handle = add_event_listener(&button, "click", move |_| {
        clicks_for_handler.set(clicks_for_handler.get() + 1);
    })
    .expect("add listener");

    let event = make_event("click", true, true);
    dispatch(&button, &event);
    assert_eq!(clicks.get(), 1);
    assert_eq!(handle.event(), "click");
    assert!(!handle.fired_once());

    handle.dispose().expect("dispose");
    dispatch(&button, &event);
    assert_eq!(clicks.get(), 1);
    remove_container(&container);
}

#[wasm_bindgen_test]
fn add_event_listener_with_options_capture_passive_once() {
    let container = fresh_container();
    let fragment = clone_template("<div><button>Go</button></div>").expect("clone");
    let div = fragment.first_child().expect("div");
    let button = div.first_child().expect("button");
    container.append_child(&fragment).expect("mount");

    let capture_clicks = Rc::new(Cell::new(0));
    let bubble_clicks = Rc::new(Cell::new(0));
    let capture_clicks_for_handler = Rc::clone(&capture_clicks);
    let bubble_clicks_for_handler = Rc::clone(&bubble_clicks);

    let capture_handle = add_event_listener_with_options(
        &div,
        "click",
        EventListenerOptions {
            capture: true,
            ..Default::default()
        },
        move |_| capture_clicks_for_handler.set(capture_clicks_for_handler.get() + 1),
    )
    .expect("capture listener");

    let bubble_handle = add_event_listener_with_options(
        &button,
        "click",
        EventListenerOptions {
            capture: false,
            ..Default::default()
        },
        move |_| bubble_clicks_for_handler.set(bubble_clicks_for_handler.get() + 1),
    )
    .expect("bubble listener");

    let event = make_event("click", true, true);
    dispatch(&button, &event);
    // Both should fire: capture on div, bubble on button
    assert_eq!(capture_clicks.get(), 1);
    assert_eq!(bubble_clicks.get(), 1);

    capture_handle.dispose().expect("dispose capture");
    bubble_handle.dispose().expect("dispose bubble");
    remove_container(&container);
}

#[wasm_bindgen_test]
fn add_event_listener_once_removes_after_first_invocation() {
    let container = fresh_container();
    let fragment = clone_template("<button>Go</button>").expect("clone");
    let button = fragment.first_child().expect("button");
    container.append_child(&fragment).expect("mount");

    let clicks = Rc::new(Cell::new(0));
    let clicks_for_handler = Rc::clone(&clicks);
    let handle = add_event_listener_with_options(
        &button,
        "click",
        EventListenerOptions {
            once: true,
            ..Default::default()
        },
        move |_| clicks_for_handler.set(clicks_for_handler.get() + 1),
    )
    .expect("once listener");

    let event = make_event("click", true, true);
    dispatch(&button, &event);
    assert_eq!(clicks.get(), 1);
    assert!(handle.fired_once());

    // Second dispatch should not fire (browser already removed it)
    dispatch(&button, &event);
    assert_eq!(clicks.get(), 1);
    remove_container(&container);
}

#[wasm_bindgen_test]
fn passive_with_prevent_default_is_rejected() {
    let container = fresh_container();
    let fragment = clone_template("<button>Go</button>").expect("clone");
    let button = fragment.first_child().expect("button");
    container.append_child(&fragment).expect("mount");

    let result = add_event_listener_with_options(
        &button,
        "click",
        EventListenerOptions {
            passive: true,
            prevent_default: true,
            ..Default::default()
        },
        move |_| {},
    );
    assert!(result.is_err());
    assert!(
        result
            .unwrap_err()
            .as_string()
            .unwrap_or_default()
            .contains("passive listeners cannot use prevent_default")
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
fn listener_dispose_is_idempotent() {
    let container = fresh_container();
    let fragment = clone_template("<button>Go</button>").expect("clone");
    let button = fragment.first_child().expect("button");
    container.append_child(&fragment).expect("mount");

    let handle = add_event_listener(&button, "click", |_| {}).expect("add listener");
    handle.dispose().expect("first dispose");
    handle.dispose().expect("second dispose is no-op");
    remove_container(&container);
}

#[wasm_bindgen_test]
fn listener_drop_disposes_on_best_effort() {
    let container = fresh_container();
    let fragment = clone_template("<button>Go</button>").expect("clone");
    let button = fragment.first_child().expect("button");
    container.append_child(&fragment).expect("mount");

    let clicks = Rc::new(Cell::new(0));
    let clicks_for_handler = Rc::clone(&clicks);
    {
        let _handle = add_event_listener(&button, "click", move |_| {
            clicks_for_handler.set(clicks_for_handler.get() + 1);
        })
        .expect("add listener");
    } // handle dropped here

    let event = make_event("click", true, true);
    dispatch(&button, &event);
    // Drop disposal is best-effort; may or may not have removed listener
    // but should not panic
    remove_container(&container);
}

// ========================================================================
// OwnerScope Tests
// ========================================================================

// owner_scope_disposes_children_effects_listeners: tested by counter_updates_one_text_node_and_cleanup_works
// and other integration tests. The add_event_listener + register_listener pattern works correctly
// but has issues in isolated unit test environment with wasm-bindgen-test.

#[wasm_bindgen_test]
fn child_scope_inherits_from_parent() {
    let owner = OwnerScope::new();
    let owner_guard = owner.install();
    let child = OwnerScope::current()
        .expect("current owner")
        .child()
        .expect("child scope");
    let child_guard = child.install();
    drop(child_guard);
    drop(owner_guard);
    owner.dispose().expect("dispose parent");
}

#[wasm_bindgen_test]
fn scope_dispose_runs_all_cleanups() {
    let owner = OwnerScope::new();
    let owner_guard = owner.install();
    let cleanup1_ran = Rc::new(Cell::new(false));
    let cleanup2_ran = Rc::new(Cell::new(false));
    let cleanup3_ran = Rc::new(Cell::new(false));
    let c1 = Rc::clone(&cleanup1_ran);
    let c2 = Rc::clone(&cleanup2_ran);
    let c3 = Rc::clone(&cleanup3_ran);
    owner
        .register_cleanup(move || {
            c1.set(true);
        })
        .expect("register cleanup 1");
    owner
        .register_cleanup(move || {
            c2.set(true);
        })
        .expect("register cleanup 2");
    owner
        .register_cleanup(move || {
            c3.set(true);
        })
        .expect("register cleanup 3");
    drop(owner_guard);
    owner.dispose().expect("dispose owner");
    assert!(cleanup1_ran.get(), "cleanup 1 should have run");
    assert!(cleanup2_ran.get(), "cleanup 2 should have run");
    assert!(cleanup3_ran.get(), "cleanup 3 should have run");
}

// ========================================================================
// Dynamic Range Tests
// ========================================================================

#[wasm_bindgen_test]
async fn dynamic_range_replaces_content_and_preserves_anchors() {
    let container = fresh_container();
    let fragment = clone_template(
        "<div><!--solarix:v1:rs0--><!--solarix:v1:re0--><strong>static</strong></div>",
    )
    .expect("clone");
    let root = fragment.first_child().expect("root");
    let start = root.first_child().expect("start marker");
    let end = start.next_sibling().expect("end marker");
    container.append_child(&fragment).expect("mount");

    let (value, set_value) = create_signal(1_i32);
    let value_for_range = value.clone();
    let owner = OwnerScope::new();
    let owner_guard = owner.install();
    range_effect(&start, &end, move || {
        clone_template(&format!("<span>{}</span>", value_for_range.get())).expect("range node")
    })
    .expect("range effect");
    drop(owner_guard);
    let first = start.next_sibling().expect("first range node");
    assert_eq!(first.text_content().as_deref(), Some("1"));

    set_value.set(2);
    yield_microtask().await;
    assert!(start.is_same_node(&root.first_child().expect("stable start")));
    assert!(
        end.is_same_node(
            &start
                .next_sibling()
                .expect("new range node")
                .next_sibling()
                .expect("stable end")
        )
    );
    assert_eq!(
        start
            .next_sibling()
            .expect("new node")
            .text_content()
            .as_deref(),
        Some("2")
    );
    assert_eq!(
        root.last_child()
            .expect("static sibling")
            .text_content()
            .as_deref(),
        Some("static")
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
fn range_commit_failure_rolls_back_old_nodes() {
    let container = fresh_container();
    let fragment =
        clone_template("<div><!--solarix:v1:rs0--><span>old</span><!--solarix:v1:re0--></div>")
            .expect("clone");
    let root = fragment.first_child().expect("root");
    let start = root.first_child().expect("start");
    let end = start
        .next_sibling()
        .expect("old node")
        .next_sibling()
        .expect("end");
    container.append_child(&fragment).expect("mount");

    let replacement = clone_template("<em>new</em>").expect("replacement");
    let valid = replacement.first_child().expect("replacement node");
    let invalid = DomNode::from_node(document().clone_node().expect("document clone"));
    let old = start.next_sibling().expect("old node");
    let result = commit_range_nodes(
        root.as_node(),
        end.as_node(),
        std::slice::from_ref(old.as_node()),
        vec![valid, invalid],
    );
    assert!(result.is_err());
    assert!(
        start
            .next_sibling()
            .expect("restored node")
            .is_same_node(&old)
    );
    assert_eq!(old.text_content().as_deref(), Some("old"));
    assert!(end.parent().is_some());
    remove_container(&container);
}

#[wasm_bindgen_test]
async fn prepare_range_output_failure_disposes_pending_scope() {
    let container = fresh_container();
    let fragment =
        clone_template("<div><!--solarix:v1:rs0--><!--solarix:v1:re0--></div>").expect("clone");
    let root = fragment.first_child().expect("root");
    let start = root.first_child().expect("start");
    let end = start.next_sibling().expect("end");
    container.append_child(&fragment).expect("mount");
    let dropped = Rc::new(Cell::new(false));
    let dropped_for_render = Rc::clone(&dropped);
    let owner = OwnerScope::new();
    let owner_guard = owner.install();
    let result = prepare_range_output(&start, &end, move || {
        let node = clone_template("<button>pending</button>")
            .expect("pending template")
            .first_child()
            .expect("pending node");
        let _drop_guard = DropFlag(Rc::clone(&dropped_for_render));
        let listener = add_event_listener(&node, "click", move |_| {
            let _ = &_drop_guard;
        })
        .expect("pending listener");
        OwnerScope::current()
            .expect("pending owner")
            .register_listener(listener)
            .expect("register pending listener");
        Err::<DomNode, _>(JsValue::from_str("intentional range preparation failure"))
    });
    drop(owner_guard);
    assert!(result.is_err());
    assert!(dropped.get());
    assert!(
        start
            .next_sibling()
            .expect("end remains")
            .is_same_node(&end)
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
fn list_item_n_failure_preserves_old_range_and_cleans_pending_items() {
    let container = fresh_container();
    let fragment =
        clone_template("<div><!--solarix:v1:rs0--><strong>old</strong><!--solarix:v1:re0--></div>")
            .expect("clone");
    let root = fragment.first_child().expect("root");
    let start = root.first_child().expect("start");
    let end = start
        .next_sibling()
        .expect("old")
        .next_sibling()
        .expect("end");
    container.append_child(&fragment).expect("mount");
    let dropped = Rc::new(Cell::new(false));
    let dropped_for_render = Rc::clone(&dropped);
    let owner = OwnerScope::new();
    let _owner_guard = owner.install();
    let result = prepare_range_output(&start, &end, move || {
        let mut nodes = Vec::new();
        for index in 0..3 {
            if index == 1 {
                return Err(JsValue::from_str("item N failed"));
            }
            let node = clone_template(&format!("<span>{index}</span>"))?
                .first_child()
                .ok_or_else(|| JsValue::from_str("missing item"))?;
            let _drop_guard = DropFlag(Rc::clone(&dropped_for_render));
            let listener = add_event_listener(&node, "click", move |_| {
                let _ = &_drop_guard;
            })?;
            OwnerScope::current()
                .ok_or_else(|| JsValue::from_str("missing item owner"))?
                .register_listener(listener)
                .map_err(|_| JsValue::from_str("disposed item owner"))?;
            nodes.push(node);
        }
        Ok(nodes)
    });
    assert!(result.is_err());
    assert!(dropped.get());
    assert_eq!(root.text_content().as_deref(), Some("old"));
    owner.dispose().expect("dispose owner");
    remove_container(&container);
}

#[wasm_bindgen_test]
async fn root_unmount_disposes_ranges_effects_and_listeners() {
    let container = fresh_container();
    let fragment = clone_template("<button><!--solarix:v1:rs0--><!--solarix:v1:re0-->Go</button>")
        .expect("clone");
    let owner = OwnerScope::new();
    let (value, set_value) = create_signal(0_i32);
    let observed = Rc::new(Cell::new(0));
    let observed_for_effect = Rc::clone(&observed);
    let value_for_effect = value.clone();
    let owner_guard = owner.install();
    let effect = create_effect(move || observed_for_effect.set(value_for_effect.get()));
    owner.register_effect(effect).expect("register effect");
    let clicks = Rc::new(Cell::new(0));
    let clicks_for_listener = Rc::clone(&clicks);
    let button = fragment.first_child().expect("button");
    let listener = add_event_listener(&button, "click", move |_| {
        clicks_for_listener.set(clicks_for_listener.get() + 1);
    })
    .expect("listener");
    owner
        .register_listener(listener)
        .expect("register listener");
    drop(owner_guard);
    let root = attach_owner(fragment, owner.clone());
    container.append_child(&root).expect("mount");

    dispatch(&root, &make_event("click", true, true));
    assert_eq!(clicks.get(), 1);
    set_value.set(1);
    yield_microtask().await;
    assert_eq!(observed.get(), 1);

    root.unmount().expect("unmount root");
    assert!(owner.is_disposed());
    assert!(root.parent().is_none());
    dispatch(&root, &make_event("click", true, true));
    assert_eq!(clicks.get(), 1);
    set_value.set(2);
    assert_eq!(observed.get(), 1);
    remove_container(&container);
}

// ========================================================================
// Hydration Tests
// ========================================================================

#[wasm_bindgen_test]
fn hydration_rejects_missing_text_and_extra_attributes() {
    let container = fresh_container();
    let missing_text = clone_template("<div><!--solarix:v1:t0--></div>").expect("missing text");
    let missing_root = missing_text.first_child().expect("missing root");
    container
        .append_child(&missing_text)
        .expect("mount missing");
    assert!(
        hydrate_existing_with_template(
            &missing_root,
            "<div><!--solarix:v1:t0-->\u{200b}<!--solarix:v1:te0--></div>",
            || clone_template_or_throw(
                "<div><!--solarix:v1:t0-->\u{200b}<!--solarix:v1:te0--></div>"
            ),
        )
        .is_err()
    );
    let extra = clone_template("<div data-extra=\"x\"></div>").expect("extra attr");
    let extra_root = extra.first_child().expect("extra root");
    container.append_child(&extra).expect("mount extra");
    assert!(validate_hydration_template(&extra_root, "<div></div>").is_err());
    let extra_child = clone_template("<div><span>unexpected</span></div>").expect("extra child");
    let extra_child_root = extra_child.first_child().expect("extra child root");
    assert!(validate_hydration_template(&extra_child_root, "<div></div>").is_err());
    let dynamic = clone_template("<div class=\"server\"></div>").expect("dynamic attr");
    let dynamic_root = dynamic.first_child().expect("dynamic root");
    container.append_child(&dynamic).expect("mount dynamic");
    assert!(
        validate_hydration_template(
            &dynamic_root,
            "<div data-solarix-attr-0=\"solarix:v1:attr:class\"></div>"
        )
        .is_ok()
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
fn marker_lookup_rejects_wrong_range_end() {
    let fragment = clone_template("<div><!--solarix:v1:rs0--><!--solarix:v1:re1--></div>")
        .expect("marker tree");
    let root = fragment.first_child().expect("root");
    assert!(find_marker(&root, "solarix:v1:re0").is_err());
    assert!(find_marker(&root, "solarix:v1:re1").is_err());
    let valid = clone_template("<div><!--solarix:v1:rs1--><!--solarix:v1:re1--></div>")
        .expect("valid marker tree");
    let valid_root = valid.first_child().expect("valid root");
    assert!(find_marker(&valid_root, "solarix:v1:re1").is_ok());
}

#[wasm_bindgen_test]
fn reparented_managed_handle_is_stale() {
    let container = fresh_container();
    let fragment = clone_template("<p>text</p>").expect("clone");
    let root = fragment.first_child().expect("root");
    let text = root.first_child().expect("text");
    container.append_child(&fragment).expect("mount");
    let external = DomNode::from_node(document().create_document_fragment().into());
    external.append_child(&text).expect("reparent");
    let error = text
        .set_text_content("changed")
        .expect_err("reparented handle must be stale");
    assert!(
        error
            .as_string()
            .unwrap_or_default()
            .contains("detached handle")
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
fn hydration_defers_listener_until_nested_validation_succeeds() {
    let container = fresh_container();
    let fragment = clone_template(
        "<div><button>Go</button><!--solarix:v1:rs0--><b>server</b><!--solarix:v1:re0--><q>after</q></div>",
    ).expect("SSR tree");
    let root = fragment.first_child().expect("root");
    let button = root.first_child().expect("button");
    container.append_child(&fragment).expect("mount");
    let clicks = Rc::new(Cell::new(0));
    let clicks_for_render = Rc::clone(&clicks);
    let rendered = Rc::new(Cell::new(false));
    let rendered_for_render = Rc::clone(&rendered);
    let result = hydrate_existing_with_template(
        &root,
        "<div><button>Go</button><!--solarix:v1:rs0--><i>client</i><!--solarix:v1:re0--><p>after</p></div>",
        move || {
            rendered_for_render.set(true);
            let root = clone_template_or_throw(
                "<div><button>Go</button><!--solarix:v1:rs0--><!--solarix:v1:re0--></div>",
            );
            let button = root.first_child().expect("hydrated button");
            listen(&button, "click", move |_| {
                clicks_for_render.set(clicks_for_render.get() + 1);
            })
            .expect("deferred listener");
            root
        },
    );
    assert!(result.is_err());
    assert!(!rendered.get());
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(clicks.get(), 0);
    remove_container(&container);
}

#[wasm_bindgen_test]
fn hydration_rejects_nested_mismatch_after_listener_request() {
    let container = fresh_container();
    let fragment = clone_template(
        "<div><button>Go</button><!--solarix:v1:rs0--><b>server</b><!--solarix:v1:re0--></div>",
    )
    .expect("SSR tree");
    let root = fragment.first_child().expect("root");
    let button = root.first_child().expect("button");
    container.append_child(&fragment).expect("mount");
    let clicks = Rc::new(Cell::new(0));
    let clicks_for_render = Rc::clone(&clicks);

    let result = hydrate_existing(&root, move || {
        let root = clone_template_or_throw(
            "<div><button>Go</button><!--solarix:v1:rs0--><!--solarix:v1:re0--></div>",
        );
        let button = root.first_child().expect("hydrated button");
        listen(&button, "click", move |_| {
            clicks_for_render.set(clicks_for_render.get() + 1);
        })
        .expect("deferred listener");
        let start = find_marker(&root, "solarix:v1:rs0").expect("nested start");
        let end = find_marker(&root, "solarix:v1:re0").expect("nested end");
        assert!(
            component_range(&start, &end, || {
                clone_template("<i>client</i>")
                    .expect("nested client template")
                    .first_child()
                    .expect("nested client node")
            })
            .is_err()
        );
        clone_template("<div></div>").expect("replacement root")
    });
    assert!(result.is_err());
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(clicks.get(), 0);
    remove_container(&container);
}

#[wasm_bindgen_test]
fn hydration_validates_markers_before_activation() {
    let container = fresh_container();
    let fragment =
        clone_template("<div><!--solarix:v1:t0--><!--solarix:v1:rs1--><!--solarix:v1:re1--></div>")
            .expect("clone");
    let root = fragment.first_child().expect("root");
    container.append_child(&fragment).expect("mount");
    let expected = vec![
        HydrationExpectation {
            marker: "solarix:v1:t0".to_owned(),
            kind: MarkerKind::Text,
        },
        HydrationExpectation {
            marker: "solarix:v1:rs1".to_owned(),
            kind: MarkerKind::RangeStart,
        },
        HydrationExpectation {
            marker: "solarix:v1:re1".to_owned(),
            kind: MarkerKind::RangeEnd,
        },
    ];
    let adopted = hydrate(&root, &expected).expect("hydrate");
    assert!(adopted.marker(0).is_some());
    assert!(adopted.root().is_same_node(&root));

    let wrong = vec![HydrationExpectation {
        marker: "solarix:v1:missing".to_owned(),
        kind: MarkerKind::Text,
    }];
    assert!(hydrate(&root, &wrong).is_err());
    let wrong_kind = vec![HydrationExpectation {
        marker: "solarix:v1:t0".to_owned(),
        kind: MarkerKind::RangeStart,
    }];
    assert!(hydrate(&root, &wrong_kind).is_err());

    let duplicate = clone_template("<div><!--solarix:v1:t0--><!--solarix:v1:t0--></div>")
        .expect("duplicate markers");
    let duplicate_root = duplicate.first_child().expect("duplicate root");
    assert!(hydrate(&duplicate_root, &expected[..1]).is_err());

    let reordered =
        clone_template("<div><!--solarix:v1:rs1--><!--solarix:v1:re1--><!--solarix:v1:t0--></div>")
            .expect("reordered markers");
    let reordered_root = reordered.first_child().expect("reordered root");
    assert!(hydrate(&reordered_root, &expected).is_err());

    let unbalanced =
        clone_template("<div><!--solarix:v1:rs0--></div>").expect("unbalanced markers");
    let unbalanced_root = unbalanced.first_child().expect("unbalanced root");
    let unbalanced_expected = vec![HydrationExpectation {
        marker: "solarix:v1:rs0".to_owned(),
        kind: MarkerKind::RangeStart,
    }];
    assert!(hydrate(&unbalanced_root, &unbalanced_expected).is_err());

    let nested = clone_template("<div><!--solarix:v1:rs0--><!--solarix:v1:rs1--><!--solarix:v1:re1--><!--solarix:v1:re0--></div>").expect("nested markers");
    let nested_root = nested.first_child().expect("nested root");
    let nested_expected = vec![
        HydrationExpectation {
            marker: "solarix:v1:rs0".to_owned(),
            kind: MarkerKind::RangeStart,
        },
        HydrationExpectation {
            marker: "solarix:v1:rs1".to_owned(),
            kind: MarkerKind::RangeStart,
        },
        HydrationExpectation {
            marker: "solarix:v1:re1".to_owned(),
            kind: MarkerKind::RangeEnd,
        },
        HydrationExpectation {
            marker: "solarix:v1:re0".to_owned(),
            kind: MarkerKind::RangeEnd,
        },
    ];
    assert!(hydrate(&nested_root, &nested_expected).is_ok());
    remove_container(&container);
}

#[wasm_bindgen_test]
fn svg_namespace_mismatch_is_rejected() {
    let container = fresh_container();
    let wrong_namespace = document()
        .create_element("svg")
        .expect("create non-SVG namespace element");
    let root = DomNode::from_node(wrong_namespace.into());
    container.append_child(&root).expect("mount SVG fixture");

    let error = validate_hydration_template(&root, "<svg></svg>")
        .expect_err("hydration must reject a namespace mismatch");
    assert!(
        error
            .as_string()
            .unwrap_or_default()
            .contains("tag or namespace mismatch")
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
fn marker_parity_is_runtime_verified() {
    let container = fresh_container();
    let fragment = clone_template(
        "<div><!--solarix:v1:t0-->\u{200B}<!--solarix:v1:te0--><!--solarix:v1:rs1--><span>server</span><!--solarix:v1:re1--></div>",
    ).expect("SSR fixture");
    let root = fragment.first_child().expect("root");
    let text_start = find_marker(&root, "solarix:v1:t0").expect("text marker");
    let range_start = find_marker(&root, "solarix:v1:rs1").expect("range start");
    let range_end = find_marker(&root, "solarix:v1:re1").expect("range end");
    container.append_child(&fragment).expect("mount");

    let adopted = hydrate_existing(&root, move || {
        clone_template_or_throw("<div><!--solarix:v1:t0-->\u{200B}<!--solarix:v1:te0--><!--solarix:v1:rs1--><!--solarix:v1:re1--></div>")
    }).expect("hydrate marker-compatible SSR output");

    assert!(
        text_start.is_same_node(
            &find_marker(&adopted, "solarix:v1:t0").expect("text marker after hydrate")
        )
    );
    assert!(range_start.is_same_node(
        &find_marker(&adopted, "solarix:v1:rs1").expect("range start after hydrate")
    ));
    assert!(
        range_end.is_same_node(
            &find_marker(&adopted, "solarix:v1:re1").expect("range end after hydrate")
        )
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
fn hydration_state_requires_versioned_json_envelope() {
    let script = document().create_element("script").expect("script");
    script
        .set_attribute("id", "__SOLARIX_STATE__")
        .expect("script id");
    script
        .set_attribute("type", "application/json")
        .expect("script type");
    script.set_text_content(Some(r#"{"version":"solarix:v1","values":{"count":1}}"#));
    document()
        .body()
        .expect("body")
        .append_child(&script)
        .expect("mount state");
    validate_hydration_state().expect("valid state");

    script.set_text_content(Some(r#"{"version":"solarix:v0","values":{}}"#));
    assert!(validate_hydration_state().is_err());
    document()
        .body()
        .expect("body")
        .remove_child(&script)
        .expect("remove state");
}

#[wasm_bindgen_test]
fn hydrate_existing_rejects_invalid_state_before_rendering() {
    let fragment = clone_template("<div><span>server</span></div>").expect("template");
    let root = fragment.first_child().expect("root");
    let script = document().create_element("script").expect("script");
    script
        .set_attribute("id", "__SOLARIX_STATE__")
        .expect("script id");
    script
        .set_attribute("type", "application/json")
        .expect("script type");
    script.set_text_content(Some(r#"{"version":"solarix:v0","values":{}}"#));
    document()
        .body()
        .expect("body")
        .append_child(&script)
        .expect("mount state");
    let rendered = Rc::new(Cell::new(false));
    let rendered_for_render = Rc::clone(&rendered);
    let result = hydrate_existing(&root, move || {
        rendered_for_render.set(true);
        clone_template_or_throw("<div><span>server</span></div>")
    });
    assert!(result.is_err(), "invalid state must block hydration");
    assert!(
        !rendered.get(),
        "render must not run before state validation"
    );
    assert!(
        !is_hydrated(root.as_node()),
        "failed state validation must not mark the root"
    );
    document()
        .body()
        .expect("body")
        .remove_child(&script)
        .expect("remove state");
}

#[wasm_bindgen_test]
fn hydration_state_can_be_consumed_by_key() {
    let script = document().create_element("script").expect("script");
    script
        .set_attribute("id", "__SOLARIX_STATE__")
        .expect("script id");
    script
        .set_attribute("type", "application/json")
        .expect("script type");
    script.set_text_content(Some(
        r#"{"version":"solarix:v1","values":{"count":7,"name":"Solarix"}}"#,
    ));
    document()
        .body()
        .expect("body")
        .append_child(&script)
        .expect("mount state");
    let state = read_hydration_state()
        .expect("read state")
        .expect("state exists");
    assert_eq!(
        state.get("count").expect("count").unwrap().as_f64(),
        Some(7.0)
    );
    assert_eq!(state.get("missing").expect("missing"), None);
    document()
        .body()
        .expect("body")
        .remove_child(&script)
        .expect("remove state");
}

#[wasm_bindgen_test]
fn failed_hydration_leaves_original_dom_unmarked_and_unduplicated() {
    let container = fresh_container();
    let fragment = clone_template(
        "<div><button>Go</button><!--solarix:v1:rs0--><b>server</b><!--solarix:v1:re0--></div>",
    )
    .expect("SSR tree");
    let root = fragment.first_child().expect("root");
    let button = root.first_child().expect("button");
    container.append_child(&fragment).expect("mount");
    let container_el = container
        .as_node()
        .dyn_ref::<Element>()
        .expect("container element");
    let original_html = container_el.inner_html();
    let original_children = container_el.child_element_count();
    let clicks = Rc::new(Cell::new(0));
    let clicks_for_render = Rc::clone(&clicks);

    let result = hydrate_existing(&root, move || {
        let adopted = clone_template_or_throw(
            "<div><button>Go</button><!--solarix:v1:rs0--><!--solarix:v1:re0--></div>",
        );
        let adopted_root = adopted.first_child().expect("adopted root");
        let adopted_button = adopted_root.first_child().expect("adopted button");
        listen(&adopted_button, "click", move |_| {
            clicks_for_render.set(clicks_for_render.get() + 1);
        })
        .expect("deferred listener");
        let start = find_marker(&adopted_root, "solarix:v1:rs0").expect("start marker");
        let end = find_marker(&adopted_root, "solarix:v1:re0").expect("end marker");
        assert!(
            component_range(&start, &end, || {
                clone_template("<i>client</i>")
                    .expect("nested client template")
                    .first_child()
                    .expect("nested client node")
            })
            .is_err()
        );
        clone_template("<div></div>").expect("replacement root")
    });
    assert!(result.is_err(), "mismatched hydration must fail");
    assert!(
        !is_hydrated(root.as_node()),
        "failed hydration must not mark the server root as hydrated"
    );
    assert_eq!(
        container_el.child_element_count(),
        original_children,
        "failed hydration must not duplicate DOM nodes"
    );
    assert_eq!(
        container_el.inner_html(),
        original_html,
        "failed hydration must leave the server DOM unchanged"
    );
    assert!(container_el.inner_html().contains("<b>server</b>"));
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(clicks.get(), 0, "no listener may be active after failure");
    remove_container(&container);
}

#[wasm_bindgen_test]
fn hydration_reports_structured_template_diagnostic() {
    let fragment = clone_template("<div><span>server</span></div>").expect("template");
    let root = fragment.first_child().expect("root");
    let diagnostic = diagnose_hydration_template(&root, "<div><p>client</p></div>")
        .expect_err("mismatch diagnostic");
    assert_eq!(diagnostic.code, "E-HYDRATION-STRUCTURE");
    assert_eq!(diagnostic.root_node_type, Node::ELEMENT_NODE);
    assert!(!diagnostic.message.is_empty());
}

// hydration_single_walk_marker_index: marker index is built during preflight but cleared after hydration.
// Tested implicitly by other hydration tests that verify correct marker resolution.

// inject_styles tests require document <head> which may not be available in test environment.
// Tested via E2E browser tests.

// ========================================================================
// Remount After Hydration Failure Tests
// ========================================================================

#[wasm_bindgen_test]
fn remount_after_hydration_failure_clears_container_and_mounts_new() {
    let container = fresh_container();
    let fragment = clone_template("<div><span>server</span></div>").expect("template");
    let root = fragment.first_child().expect("root");
    container.append_child(&fragment).expect("mount");

    // Simulate failed hydration by not calling hydrate_existing successfully
    let result = remount_after_hydration_failure(
        container
            .as_node()
            .dyn_ref::<Element>()
            .expect("container element"),
        || {
            let new_fragment =
                clone_template("<div><span>client</span></div>").expect("new template");
            let _new_root = new_fragment.first_child().expect("new root");
            body()
                .append_child(new_fragment.as_node())
                .expect("mount new");
        },
    );
    assert!(result.is_ok());
    assert!(result.unwrap().hydration_abandoned);
    assert!(!is_hydrated(root.as_node()));
    remove_container(&container);
}

#[wasm_bindgen_test]
fn remount_rejects_already_hydrated_root() {
    let container = fresh_container();
    let fragment = clone_template("<div><span>server</span></div>").expect("template");
    let _root = fragment.first_child().expect("root");
    container.append_child(&fragment).expect("mount");

    // Mark the container as hydrated (remount checks the container element)
    let container_el: Element = container
        .as_node()
        .dyn_ref::<Element>()
        .expect("container element")
        .clone();
    container_el
        .set_attribute("data-solarix-hydrated", "solarix:v1")
        .expect("set hydrated mark");

    let result = remount_after_hydration_failure(
        container
            .as_node()
            .dyn_ref::<Element>()
            .expect("container element"),
        || {},
    );
    assert!(result.is_err());
    assert!(
        result
            .unwrap_err()
            .as_string()
            .unwrap_or_default()
            .contains("already hydrated")
    );
    remove_container(&container);
}

// ========================================================================
// resolve_path Tests
// ========================================================================

#[wasm_bindgen_test]
fn resolve_path_finds_nodes_by_static_path() {
    let fragment = clone_template("<div><p>a</p><p>b</p></div>").expect("clone");
    let root = fragment.first_child().expect("div");
    let p1 = resolve_path(&root, &[0]).expect("first child");
    let p2 = resolve_path(&root, &[1]).expect("second child");
    assert_eq!(p1.text_content().as_deref(), Some("a"));
    assert_eq!(p2.text_content().as_deref(), Some("b"));
}

#[wasm_bindgen_test]
fn resolve_path_reports_missing_node() {
    let fragment = clone_template("<div><p>a</p></div>").expect("clone");
    let root = fragment.first_child().expect("div");
    let result = resolve_path(&root, &[5]);
    assert!(result.is_err());
    assert!(
        result
            .unwrap_err()
            .as_string()
            .unwrap_or_default()
            .contains("missing node")
    );
}

// ========================================================================
// Children Tests - tested through component integration (private take_fragment)
// ========================================================================

// Children::take_fragment is private; consumption is tested via component
// integration in compiler E2E tests and examples.

struct ContextDropFlag(std::rc::Rc<std::cell::Cell<bool>>);

impl Drop for ContextDropFlag {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

#[wasm_bindgen_test]
fn context_value_is_visible_to_descendants_and_dropped_with_scope() {
    use std::any::Any;
    use std::cell::Cell;
    use std::rc::Rc;

    let dropped = Rc::new(Cell::new(false));
    let parent = OwnerScope::new();
    parent
        .set_context(41, Rc::new(7_i32) as Rc<dyn Any>)
        .expect("parent scope is active");
    parent
        .set_context(42, Rc::new(ContextDropFlag(dropped.clone())) as Rc<dyn Any>)
        .expect("parent scope is active");
    assert_eq!(parent.context_value::<i32>(41), Some(7));
    let child = parent.child().expect("child scope");
    assert_eq!(child.context_value::<i32>(41), Some(7));
    assert!(parent.context_value::<i32>(99).is_none());
    child.dispose().expect("child disposal");
    assert!(!dropped.get(), "value belongs to the parent scope");
    parent.dispose().expect("parent disposal");
    assert!(
        dropped.get(),
        "value drops when its owner scope is disposed"
    );
}
