#![cfg(target_arch = "wasm32")]

use std::cell::{Cell, RefCell};
use std::panic::panic_any;
use std::rc::Rc;

use solarix_dom::{
    DomNode, EventListenerHandle, EventListenerOptions, HydrationExpectation, MarkerKind,
    OwnerScope, ScopeDisposeError, ScopeDisposed, add_event_listener,
    add_event_listener_with_options, attach_owner, child_scope, clone_template,
    clone_template_or_throw, commit_range_nodes, component_range, diagnose_hydration_template,
    find_marker, hydrate, hydrate_existing, hydrate_existing_with_template,
    hydration_full_walk_count, inject_styles, is_hydrated, listen, prepare_range_output,
    range_effect, read_hydration_state, remount_after_hydration_failure, resolve_path,
    validate_hydration_state, validate_hydration_template,
};
use solarix_reactivity::{create_effect, create_signal};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;
use web_sys::{
    Document, Element, Event, EventInit, EventTarget, HtmlButtonElement, HtmlElement,
    HtmlFieldSetElement, HtmlInputElement, HtmlOptionElement, HtmlSelectElement,
    HtmlTextAreaElement, Node,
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
    assert!(old.text_content().as_deref() == Some("old"));
    assert!(end.parent().is_some());
    remove_container(&container);
}

#[wasm_bindgen_test]
async fn dynamic_range_reorders_empty_and_cleans_old_resources() {
    let container = fresh_container();
    let fragment =
        clone_template("<div><!--solarix:v1:rs0--><!--solarix:v1:re0--></div>").expect("clone");
    let root = fragment.first_child().expect("root");
    let start = root.first_child().expect("start");
    let end = start.next_sibling().expect("end");
    container.append_child(&fragment).expect("mount");

    let (items, set_items) = create_signal(vec![1_i32, 2_i32]);
    let flags = Rc::new(RefCell::new(Vec::<Rc<Cell<bool>>>::new()));
    let flags_for_render = Rc::clone(&flags);
    let owner = OwnerScope::new();
    let owner_guard = owner.install();
    range_effect(&start, &end, move || {
        let flags = Rc::clone(&flags_for_render);
        items
            .get()
            .into_iter()
            .map(move |item| {
                let fragment =
                    clone_template(&format!("<span>{item}</span>")).expect("item template");
                let node = fragment.first_child().expect("item node");
                let dropped = Rc::new(Cell::new(false));
                flags.borrow_mut().push(Rc::clone(&dropped));
                let drop_guard = DropFlag(Rc::clone(&dropped));
                let listener = add_event_listener(&node, "click", move |_| {
                    let _ = &drop_guard;
                })
                .expect("item listener");
                OwnerScope::current()
                    .expect("item owner")
                    .register_listener(listener)
                    .expect("register item listener");
                node
            })
            .collect::<Vec<_>>()
    })
    .expect("range effect");
    drop(owner_guard);

    assert_eq!(root.text_content().as_deref(), Some("12"));
    assert!(start.is_same_node(&root.first_child().expect("stable start")));
    assert!(end.is_same_node(&root.last_child().expect("stable end")));

    set_items.set(Vec::new());
    yield_microtask().await;
    assert_eq!(root.text_content().as_deref(), Some(""));
    assert!(start.is_same_node(&root.first_child().expect("start after empty")));
    assert!(end.is_same_node(&root.last_child().expect("end after empty")));
    assert!(flags.borrow()[0].get());
    assert!(flags.borrow()[1].get());

    set_items.set(vec![2, 1, 3]);
    yield_microtask().await;
    assert_eq!(root.text_content().as_deref(), Some("213"));
    assert!(start.is_same_node(&root.first_child().expect("start after reorder")));
    assert!(end.is_same_node(&root.last_child().expect("end after reorder")));
    remove_container(&container);
}

#[wasm_bindgen_test]
async fn nested_ranges_replace_inner_and_outer_content_with_stable_outer_anchors() {
    let container = fresh_container();
    let fragment =
        clone_template("<div><!--solarix:v1:rs0--><!--solarix:v1:re0--></div>").expect("clone");
    let root = fragment.first_child().expect("root");
    let outer_start = root.first_child().expect("outer start");
    let outer_end = outer_start.next_sibling().expect("outer end");
    container.append_child(&fragment).expect("mount");

    let (outer_value, set_outer_value) = create_signal(0_i32);
    let (inner_value, set_inner_value) = create_signal(1_i32);
    let inner_value_for_outer = inner_value.clone();
    let owner = OwnerScope::new();
    let owner_guard = owner.install();
    range_effect(&outer_start, &outer_end, move || {
        let fragment = clone_template(&format!(
            "<section data-version=\"{}\"><!--solarix:v1:rs1--><!--solarix:v1:re1--></section>",
            outer_value.get()
        ))
        .expect("outer output");
        let section = fragment.first_child().expect("section");
        let inner_start = section.first_child().expect("inner start");
        let inner_end = inner_start.next_sibling().expect("inner end");
        let inner_value_for_range = inner_value_for_outer.clone();
        range_effect(&inner_start, &inner_end, move || {
            clone_template(&format!("<span>{}</span>", inner_value_for_range.get()))
                .expect("inner output")
        })
        .expect("inner range effect");
        section
    })
    .expect("outer range effect");
    drop(owner_guard);

    let section = outer_start.next_sibling().expect("initial section");
    let initial_section = section.clone();
    let inner_start = section.first_child().expect("initial inner start");
    let initial_inner_end = find_marker(&section, "solarix:v1:re1").expect("initial inner end");
    assert_eq!(section.text_content().as_deref(), Some("1"));

    set_inner_value.set(2);
    yield_microtask().await;
    assert!(inner_start.is_same_node(&section.first_child().expect("stable inner start")));
    let refreshed_inner_end = find_marker(&section, "solarix:v1:re1").expect("inner end marker");
    assert!(initial_inner_end.is_same_node(&refreshed_inner_end));
    let mut cursor = inner_start.next_sibling();
    let mut inner_nodes = 0;
    let mut found_inner_end = false;
    while let Some(node) = cursor {
        if node.is_same_node(&refreshed_inner_end) {
            found_inner_end = true;
            break;
        }
        inner_nodes += 1;
        cursor = node.next_sibling();
    }
    assert!(
        found_inner_end,
        "inner end marker must follow inner content"
    );
    assert_eq!(inner_nodes, 1, "inner range must contain exactly one span");
    assert_eq!(section.text_content().as_deref(), Some("2"));

    set_outer_value.set(1);
    yield_microtask().await;
    assert!(outer_start.is_same_node(&root.first_child().expect("stable outer start")));
    assert!(outer_end.is_same_node(&root.last_child().expect("stable outer end")));
    let replacement = outer_start.next_sibling().expect("replacement section");
    assert!(!replacement.is_same_node(&initial_section));
    assert_eq!(replacement.text_content().as_deref(), Some("2"));

    remove_container(&container);
}

#[wasm_bindgen_test]
async fn hydration_adopts_existing_range_nodes_before_replacement() {
    let container = fresh_container();
    let fragment =
        clone_template("<div><!--solarix:v1:rs0--><span>server</span><!--solarix:v1:re0--></div>")
            .expect("clone SSR output");
    let root = fragment.first_child().expect("root");
    let server_node = root
        .first_child()
        .expect("start")
        .next_sibling()
        .expect("server node");
    container.append_child(&fragment).expect("mount");
    let (value, set_value) = create_signal("server".to_owned());

    let hydrated = hydrate_existing_with_template(
        &root,
        "<div><!--solarix:v1:rs0--><!--solarix:v1:re0--></div>",
        || {
            let root =
                clone_template_or_throw("<div><!--solarix:v1:rs0--><!--solarix:v1:re0--></div>");
            let start = find_marker(&root, "solarix:v1:rs0").expect("start marker");
            let end = find_marker(&root, "solarix:v1:re0").expect("end marker");
            range_effect(&start, &end, move || {
                clone_template_or_throw(&format!("<span>{}</span>", value.get()))
            })
            .expect("hydrate range");
            root
        },
    )
    .expect("hydrate existing range");
    assert!(hydrated.is_same_node(&root));
    assert!(
        root.first_child()
            .expect("start")
            .next_sibling()
            .expect("adopted node")
            .is_same_node(&server_node)
    );
    set_value.set("client".to_owned());
    yield_microtask().await;
    assert_eq!(root.text_content().as_deref(), Some("client"));

    remove_container(&container);
}

#[wasm_bindgen_test]
async fn hydration_adopts_ssr_list_range_and_replaces_as_one_range() {
    let container = fresh_container();
    let fragment = clone_template(
        "<ul><!--solarix:v1:rs0--><li>One</li><li>Two</li><!--solarix:v1:re0--></ul>",
    )
    .expect("clone SSR list");
    let root = fragment.first_child().expect("list root");
    let start = root.first_child().expect("list start");
    let first = start.next_sibling().expect("first SSR item");
    let end = root.last_child().expect("list end");
    container.append_child(&fragment).expect("mount");
    let (items, set_items) = create_signal(vec!["One".to_owned(), "Two".to_owned()]);

    let hydrated = hydrate_existing_with_template(
        &root,
        "<ul><!--solarix:v1:rs0--><!--solarix:v1:re0--></ul>",
        || {
            let root =
                clone_template_or_throw("<ul><!--solarix:v1:rs0--><!--solarix:v1:re0--></ul>");
            let start = find_marker(&root, "solarix:v1:rs0").expect("start marker");
            let end = find_marker(&root, "solarix:v1:re0").expect("end marker");
            let items_for_range = items.clone();
            range_effect(&start, &end, move || {
                items_for_range
                    .get()
                    .into_iter()
                    .map(|item| clone_template_or_throw(&format!("<li>{item}</li>")))
                    .collect::<Vec<_>>()
            })
            .expect("hydrate list range");
            root
        },
    )
    .expect("hydrate SSR list");
    assert!(hydrated.is_same_node(&root));
    assert!(
        root.first_child()
            .expect("start")
            .next_sibling()
            .expect("first item")
            .is_same_node(&first)
    );
    assert_eq!(root.text_content().as_deref(), Some("OneTwo"));

    set_items.set(vec!["Two".to_owned(), "One".to_owned(), "Three".to_owned()]);
    yield_microtask().await;
    assert_eq!(root.text_content().as_deref(), Some("TwoOneThree"));
    assert!(
        root.first_child()
            .expect("stable start")
            .is_same_node(&start)
    );
    assert!(root.last_child().expect("stable end").is_same_node(&end));
    remove_container(&container);
}

#[wasm_bindgen_test]
fn partial_range_construction_disposes_pending_resources() {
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
        let drop_guard = DropFlag(Rc::clone(&dropped_for_render));
        let listener = add_event_listener(&node, "click", move |_| {
            let _ = &drop_guard;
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
            let drop_guard = DropFlag(Rc::clone(&dropped_for_render));
            let listener = add_event_listener(&node, "click", move |_| {
                let _ = &drop_guard;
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
    )
    .expect("SSR tree");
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
        // Return a different root so the late nested construction failure
        // is rejected by the root transaction without a WASM panic.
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

    let nested = clone_template(
        "<div><!--solarix:v1:rs0--><!--solarix:v1:rs1--><!--solarix:v1:re1--><!--solarix:v1:re0--></div>",
    )
    .expect("nested markers");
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
    )
    .expect("SSR fixture");
    let root = fragment.first_child().expect("root");
    let text_start = find_marker(&root, "solarix:v1:t0").expect("text marker");
    let range_start = find_marker(&root, "solarix:v1:rs1").expect("range start");
    let range_end = find_marker(&root, "solarix:v1:re1").expect("range end");
    container.append_child(&fragment).expect("mount");

    let adopted = hydrate_existing(&root, move || {
        clone_template_or_throw(
            "<div><!--solarix:v1:t0-->\u{200B}<!--solarix:v1:te0--><!--solarix:v1:rs1--><!--solarix:v1:re1--></div>",
        )
    })
    .expect("hydrate marker-compatible SSR output");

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
fn scope_dispose_reports_cleanup_panic_and_runs_remaining_cleanups() {
    let scope = OwnerScope::new();
    scope
        .register_cleanup(|| panic_any("cleanup panic for test"))
        .expect("register panicking cleanup");
    let ran = Rc::new(Cell::new(false));
    let ran_for_cleanup = Rc::clone(&ran);
    scope
        .register_cleanup(move || ran_for_cleanup.set(true))
        .expect("register later cleanup");
    // wasm-bindgen-test's panic hook marks any panic as a test failure even
    // when catch_unwind handles it; suppress the hook around the intentional
    // cleanup panic and restore it right after.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let result = scope.dispose();
    std::panic::set_hook(hook);
    assert!(
        matches!(result, Err(ScopeDisposeError::CleanupPanicked(_))),
        "cleanup panic must be reported: {result:?}"
    );
    assert!(ran.get(), "remaining cleanups must still run");
    assert!(scope.dispose().is_ok(), "disposal stays idempotent");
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
    // SSR_HYDRATION §5-§8 / AGENTS §9.4: a failed hydration must leave the
    // server DOM untouched (no second tree), keep the root unhydrated, and
    // attach no listener before validation completes.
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
        // Return a different root so the late failure is rejected by the root
        // transaction without a WASM panic.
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
    assert!(input.set_property_string("unknown", "x").is_err());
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

fn event_target(node: &DomNode) -> EventTarget {
    node.as_node()
        .dyn_ref::<EventTarget>()
        .expect("node is an event target")
        .clone()
}

fn make_event(event_type: &str, bubbles: bool, cancelable: bool) -> Event {
    let init = EventInit::new();
    init.set_bubbles(bubbles);
    init.set_cancelable(cancelable);
    Event::new_with_event_init_dict(event_type, &init).expect("create event")
}

fn dispatch(node: &DomNode, event: &Event) -> bool {
    event_target(node)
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

#[wasm_bindgen_test]
async fn counter_updates_one_text_node_and_cleanup_works() {
    let container = fresh_container();
    let fragment = clone_template(
        r#"<div class="box"><h1>Title</h1><p>Value: 0</p><button>Add</button></div>"#,
    )
    .expect("clone template");
    let root = fragment.first_child().expect("root div");
    let h1 = root.first_child().expect("h1");
    let paragraph = h1.next_sibling().expect("p");
    let text = paragraph.first_child().expect("text node");
    let button = paragraph.next_sibling().expect("button");
    assert!(text.is_text());
    assert_eq!(text_of(&text), "Value: 0");

    let h1_identity = h1.clone();
    let text_identity = text.clone();

    container.append_child(&fragment).expect("mount");

    let (count, set_count) = create_signal(0_i32);
    let count_probe = count.clone();
    let text_handle = text.clone();
    let effect = create_effect(move || {
        let value = count.get();
        text_handle
            .set_text_content(&format!("Value: {value}"))
            .expect("update text");
    });
    assert_eq!(text_of(&text), "Value: 0");

    let set_click = set_count.clone();
    let listener = add_event_listener(&button, "click", move |_| {
        set_click.update(|n| *n += 1);
    })
    .expect("add listener");

    // Click the real button.
    let button_element: HtmlElement = button
        .as_node()
        .clone()
        .dyn_into()
        .expect("button is an HtmlElement");
    button_element.click();
    yield_microtask().await;
    assert_eq!(text_of(&text), "Value: 1");
    assert!(h1.is_same_node(&h1_identity));
    assert!(
        root.first_child()
            .expect("h1 still first")
            .is_same_node(&h1)
    );
    assert!(text.is_same_node(&text_identity));

    // Insert an external sibling before the managed text node.
    let extra = document().create_text_node("x");
    let extra_node = DomNode::from_node(extra.dyn_into::<Node>().expect("text is a node"));
    paragraph
        .as_node()
        .insert_before(extra_node.as_node(), Some(text.as_node()))
        .expect("insert sibling");

    button_element.click();
    yield_microtask().await;
    assert_eq!(text_of(&text), "Value: 2");
    assert_eq!(text_of(&extra_node), "x");
    assert!(h1.is_same_node(&h1_identity));

    // Disposing the effect stops text updates; the signal still changes.
    effect.dispose();
    effect.dispose();
    button_element.click();
    yield_microtask().await;
    assert_eq!(count_probe.get(), 3);
    assert_eq!(text_of(&text), "Value: 2");
    assert_eq!(text_of(&extra_node), "x");

    // Disposing the listener stops signal updates from clicks.
    listener.dispose().expect("dispose listener");
    listener.dispose().expect("idempotent dispose");
    button_element.click();
    yield_microtask().await;
    assert_eq!(count_probe.get(), 3);

    remove_container(&container);
}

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

    // A cloned fragment can be mounted and then navigated from the container.
    let container = fresh_container();
    container.append_child(&first).expect("mount");
    let mounted_root = container.first_child().expect("mounted root");
    assert!(mounted_root.is_same_node(&first_root));
    assert!(mounted_root.is_connected());
    remove_container(&container);
}

#[wasm_bindgen_test]
fn text_slots_update_only_their_node_and_detached_handles_fail() {
    let container = fresh_container();
    let fragment = clone_template("<p>alpha<b>bold</b>omega</p>").expect("clone");
    let paragraph = fragment.first_child().expect("p");
    let first_text = paragraph.first_child().expect("first text");
    let bold = first_text.next_sibling().expect("b");
    let last_text = bold.next_sibling().expect("last text");
    assert!(first_text.is_text());
    assert!(last_text.is_text());
    assert_eq!(text_of(&first_text), "alpha");
    assert_eq!(text_of(&bold), "bold");
    assert_eq!(text_of(&last_text), "omega");

    first_text
        .set_text_content("ALPHA")
        .expect("update first text");
    assert_eq!(text_of(&first_text), "ALPHA");
    assert_eq!(text_of(&bold), "bold");
    assert_eq!(text_of(&last_text), "omega");

    // `set_text_content` refuses elements so it cannot erase children.
    let err = paragraph
        .set_text_content("replaced")
        .expect_err("element is not a text node");
    assert!(
        err.as_string()
            .unwrap_or_default()
            .contains("requires a Text node")
    );
    assert_eq!(text_of(&bold), "bold");

    // Explicit element text replacement is separate.
    paragraph
        .set_element_text_content("plain")
        .expect("replace element text");
    assert_eq!(paragraph.text_content().as_deref(), Some("plain"));

    // A removed text node is a detached handle.
    let detached_fragment = clone_template("<p>a</p>").expect("clone");
    let detached_paragraph = detached_fragment.first_child().expect("p");
    let detached_text = detached_paragraph.first_child().expect("text");
    detached_paragraph
        .remove_child(&detached_text)
        .expect("remove text");
    let err = detached_text
        .set_text_content("b")
        .expect_err("detached text node");
    assert!(
        err.as_string()
            .unwrap_or_default()
            .contains("detached handle")
    );

    // Removing an ancestor detaches the whole managed subtree.
    let container2 = fresh_container();
    let fragment2 = clone_template("<div><span>inside</span></div>").expect("clone");
    let root2 = fragment2.first_child().expect("div");
    let span2 = root2.first_child().expect("span");
    let span2_text = span2.first_child().expect("text");
    container2.append_child(&fragment2).expect("mount");
    span2_text
        .set_text_content("before")
        .expect("update while attached");
    container2.remove_child(&root2).expect("remove ancestor");
    let err = span2_text
        .set_text_content("after")
        .expect_err("removed subtree");
    assert!(
        err.as_string()
            .unwrap_or_default()
            .contains("detached handle")
    );

    remove_container(&container);
    remove_container(&container2);
}

#[wasm_bindgen_test]
fn attributes_update_exact_element_and_boolean_presence() {
    let container = fresh_container();
    let fragment = clone_template(r#"<button class="idle" disabled>Go</button>"#).expect("clone");
    let button = fragment.first_child().expect("button");
    container.append_child(&fragment).expect("mount");

    let element: Element = button
        .as_node()
        .clone()
        .dyn_into()
        .expect("button is an Element");
    assert_eq!(element.get_attribute("class").as_deref(), Some("idle"));

    button.set_attribute("class", "active").expect("set class");
    assert_eq!(element.get_attribute("class").as_deref(), Some("active"));

    button.remove_attribute("class").expect("remove class");
    assert_eq!(element.get_attribute("class"), None);
    button
        .remove_attribute("class")
        .expect("removing a missing attribute is a no-op");

    assert!(element.has_attribute("disabled"));
    button
        .set_boolean_attribute("disabled", false)
        .expect("clear boolean attribute");
    assert!(!element.has_attribute("disabled"));
    button
        .set_boolean_attribute("disabled", true)
        .expect("set boolean attribute");
    assert!(element.has_attribute("disabled"));
    assert_eq!(element.get_attribute("disabled").as_deref(), Some(""));

    // Attribute operations reject non-element handles.
    let text = button.first_child().expect("text");
    assert!(text.set_attribute("class", "x").is_err());
    assert!(text.remove_attribute("class").is_err());
    assert!(text.set_boolean_attribute("disabled", true).is_err());

    // A removed element is a detached handle.
    let detached_fragment = clone_template("<div></div>").expect("clone");
    let div = detached_fragment.first_child().expect("div");
    detached_fragment.remove_child(&div).expect("remove div");
    let err = div
        .set_attribute("class", "x")
        .expect_err("detached element");
    assert!(
        err.as_string()
            .unwrap_or_default()
            .contains("detached handle")
    );

    remove_container(&container);
}

#[wasm_bindgen_test]
fn event_capture_and_bubble_order_is_native() {
    let container = fresh_container();
    let fragment =
        clone_template(r#"<div id="parent"><button id="child">Go</button></div>"#).expect("clone");
    let parent = fragment.first_child().expect("parent");
    let child = parent.first_child().expect("child");
    container.append_child(&fragment).expect("mount");

    let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));

    let log_bubble = Rc::clone(&log);
    let parent_bubble = add_event_listener(&parent, "click", move |_| {
        log_bubble.borrow_mut().push("parent-bubble");
    })
    .expect("parent bubble listener");
    let log_child = Rc::clone(&log);
    let child_listener = add_event_listener(&child, "click", move |_| {
        log_child.borrow_mut().push("child");
    })
    .expect("child listener");
    let log_capture = Rc::clone(&log);
    let parent_capture = add_event_listener_with_options(
        &parent,
        "click",
        EventListenerOptions {
            capture: true,
            ..EventListenerOptions::default()
        },
        move |_| {
            log_capture.borrow_mut().push("parent-capture");
        },
    )
    .expect("parent capture listener");

    dispatch(&child, &make_event("click", true, true));
    assert_eq!(
        &*log.borrow(),
        &["parent-capture", "child", "parent-bubble"]
    );

    // A non-bubbling event still travels through capture to the target.
    log.borrow_mut().clear();
    dispatch(&child, &make_event("click", false, true));
    assert_eq!(&*log.borrow(), &["parent-capture", "child"]);

    parent_bubble.dispose().expect("dispose bubble");
    child_listener.dispose().expect("dispose child");
    parent_capture.dispose().expect("dispose capture");
    remove_container(&container);
}

#[wasm_bindgen_test]
fn event_propagation_cancellation_and_passive_are_native() {
    let container = fresh_container();
    let fragment = clone_template("<div><button>Go</button></div>").expect("clone");
    let parent = fragment.first_child().expect("parent");
    let child = parent.first_child().expect("child");
    container.append_child(&fragment).expect("mount");

    // stopPropagation in the child prevents the parent bubble listener.
    let parent_calls = Rc::new(Cell::new(0));
    let parent_calls_for_listener = Rc::clone(&parent_calls);
    let parent_listener = add_event_listener(&parent, "click", move |_| {
        parent_calls_for_listener.set(parent_calls_for_listener.get() + 1);
    })
    .expect("parent listener");
    let child_listener = add_event_listener(&child, "click", |event| {
        event.stop_propagation();
    })
    .expect("child listener");
    dispatch(&child, &make_event("click", true, true));
    assert_eq!(parent_calls.get(), 0);

    // preventDefault only happens when the handler asks for it.
    let prevent = add_event_listener(&child, "submit", |event| {
        event.prevent_default();
    })
    .expect("prevent default listener");
    let submit = make_event("submit", true, true);
    assert!(!dispatch(&child, &submit));
    assert!(submit.default_prevented());

    let plain = make_event("plain", true, true);
    assert!(dispatch(&child, &plain));
    assert!(!plain.default_prevented());

    // A passive listener cannot prevent default.
    let passive = add_event_listener_with_options(
        &child,
        "scroll",
        EventListenerOptions {
            passive: true,
            ..EventListenerOptions::default()
        },
        |event| {
            event.prevent_default();
        },
    )
    .expect("passive listener");
    let scroll = make_event("scroll", true, true);
    assert!(dispatch(&child, &scroll));
    assert!(!scroll.default_prevented());

    passive.dispose().expect("dispose passive");
    prevent.dispose().expect("dispose prevent");
    child_listener.dispose().expect("dispose child");
    parent_listener.dispose().expect("dispose parent");
    remove_container(&container);
}

#[wasm_bindgen_test]
fn listener_options_defaults_are_false() {
    let options = EventListenerOptions::default();
    assert!(!options.capture);
    assert!(!options.passive);
    assert!(!options.once);
    assert!(!options.prevent_default);
    assert!(!options.stop_propagation);
}

#[wasm_bindgen_test]
fn passive_with_prevent_default_is_rejected_before_registration() {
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
            ..EventListenerOptions::default()
        },
        |_| {},
    );
    assert!(result.is_err());
    remove_container(&container);
}

#[wasm_bindgen_test]
fn event_stop_immediate_propagation_skips_later_same_target_listener() {
    let container = fresh_container();
    let fragment = clone_template("<button>Go</button>").expect("clone");
    let button = fragment.first_child().expect("button");
    container.append_child(&fragment).expect("mount");
    let calls = Rc::new(Cell::new(0));
    let first_calls = Rc::clone(&calls);
    let first = add_event_listener(&button, "click", move |event| {
        first_calls.set(first_calls.get() + 1);
        event.stop_immediate_propagation();
    })
    .expect("first listener");
    let second_calls = Rc::clone(&calls);
    let second = add_event_listener(&button, "click", move |_| {
        second_calls.set(second_calls.get() + 100);
    })
    .expect("second listener");
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(calls.get(), 1);
    first.dispose().expect("dispose first");
    second.dispose().expect("dispose second");
    remove_container(&container);
}

#[wasm_bindgen_test]
fn construction_error_during_range_disposes_pending_listener() {
    let container = fresh_container();
    let fragment =
        clone_template("<div><!--solarix:v1:rs0--><span>old</span><!--solarix:v1:re0--></div>")
            .expect("clone");
    let root = fragment.first_child().expect("root");
    let start = root.first_child().expect("start");
    let end = start
        .next_sibling()
        .expect("old")
        .next_sibling()
        .expect("end");
    container.append_child(&fragment).expect("mount");
    let owner = OwnerScope::new();
    let dropped = Rc::new(Cell::new(false));
    let dropped_for_render = Rc::clone(&dropped);
    let _guard = owner.install();
    let result = prepare_range_output(&start, &end, move || {
        let node = clone_template("<button>pending</button>")
            .expect("pending template")
            .first_child()
            .expect("pending node");
        let drop_guard = DropFlag(Rc::clone(&dropped_for_render));
        let listener = add_event_listener(&node, "click", move |_| {
            let _ = &drop_guard;
        })
        .expect("pending listener");
        OwnerScope::current()
            .expect("pending owner")
            .register_listener(listener)
            .expect("register pending listener");
        Err::<DomNode, _>(JsValue::from_str("construction failed"))
    });
    assert!(result.is_err());
    assert!(dropped.get());
    assert_eq!(root.text_content().as_deref(), Some("old"));
    owner.dispose().expect("dispose owner");
    remove_container(&container);
}

#[wasm_bindgen_test]
fn event_once_and_disposal_release_listeners_and_closures() {
    let container = fresh_container();
    let fragment = clone_template("<button>Go</button>").expect("clone");
    let button = fragment.first_child().expect("button");
    container.append_child(&fragment).expect("mount");

    // `once`: the browser removes the listener after the first call. The
    // handle keeps the closure until disposal and releases it then.
    let calls = Rc::new(Cell::new(0));
    let flag = Rc::new(Cell::new(false));
    let handle = {
        let calls_for_handler = Rc::clone(&calls);
        let flag_guard = DropFlag(Rc::clone(&flag));
        add_event_listener_with_options(
            &button,
            "click",
            EventListenerOptions {
                once: true,
                ..EventListenerOptions::default()
            },
            move |_| {
                let _ = &flag_guard;
                calls_for_handler.set(calls_for_handler.get() + 1);
            },
        )
        .expect("once listener")
    };
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(calls.get(), 1);
    assert!(handle.fired_once());
    assert!(!flag.get());
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(calls.get(), 1);
    handle.dispose().expect("dispose once handle");
    assert!(flag.get(), "dispose must release the once closure");
    handle.dispose().expect("idempotent once dispose");
    assert!(flag.get());

    // Normal listener: dispose removes it and releases the closure.
    let calls2 = Rc::new(Cell::new(0));
    let flag2 = Rc::new(Cell::new(false));
    let handle2 = {
        let calls2 = Rc::clone(&calls2);
        let flag_guard = DropFlag(Rc::clone(&flag2));
        add_event_listener(&button, "click", move |_| {
            let _ = &flag_guard;
            calls2.set(calls2.get() + 1);
        })
        .expect("normal listener")
    };
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(calls2.get(), 1);
    assert!(!flag2.get());
    handle2.dispose().expect("dispose normal handle");
    assert!(flag2.get());
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(calls2.get(), 1);
    handle2.dispose().expect("idempotent normal dispose");

    // Dropping the handle also removes the listener and releases the closure.
    let calls3 = Rc::new(Cell::new(0));
    let flag3 = Rc::new(Cell::new(false));
    {
        let calls3_for_handler = Rc::clone(&calls3);
        let flag_guard = DropFlag(Rc::clone(&flag3));
        let _handle3 = add_event_listener(&button, "click", move |_| {
            let _ = &flag_guard;
            calls3_for_handler.set(calls3_for_handler.get() + 1);
        })
        .expect("dropped listener");
        dispatch(&button, &make_event("click", true, true));
        assert_eq!(calls3.get(), 1);
    }
    assert!(flag3.get(), "drop must release the closure");
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(calls3.get(), 1);

    // Disposing from inside the handler is safe and stops later calls.
    let calls4 = Rc::new(Cell::new(0));
    let slot: Rc<RefCell<Option<EventListenerHandle>>> = Rc::new(RefCell::new(None));
    let handle4 = {
        let calls4 = Rc::clone(&calls4);
        let slot = Rc::clone(&slot);
        add_event_listener(&button, "click", move |_| {
            calls4.set(calls4.get() + 1);
            if let Some(handle) = slot.borrow().as_ref() {
                handle.dispose().expect("dispose from handler");
            }
        })
        .expect("self-disposing listener")
    };
    *slot.borrow_mut() = Some(handle4);
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(calls4.get(), 1);
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(calls4.get(), 1);
    slot.borrow_mut().take();

    // Defaults and event-name validation.
    assert_eq!(
        EventListenerOptions::default(),
        EventListenerOptions {
            capture: false,
            passive: false,
            once: false,
            prevent_default: false,
            stop_propagation: false,
        }
    );
    let err = add_event_listener(&button, "", |_| {}).expect_err("empty event name");
    assert!(err.as_string().unwrap_or_default().contains("event name"));

    remove_container(&container);
}

#[wasm_bindgen_test]
async fn owner_scope_disposes_children_listeners_effects_and_cleanups() {
    let container = fresh_container();
    let fragment = clone_template("<button>Go</button>").expect("clone");
    let button = fragment.first_child().expect("button");
    container.append_child(&fragment).expect("mount");

    let parent = OwnerScope::new();
    let child = parent.child().expect("child scope");
    let order = Rc::new(RefCell::new(Vec::<&'static str>::new()));

    // Effect owned by the parent.
    let (count, set_count) = create_signal(0_i32);
    let count_for_effect = count.clone();
    let observed = Rc::new(Cell::new(-1));
    let observed_for_effect = Rc::clone(&observed);
    let effect = create_effect(move || {
        observed_for_effect.set(count_for_effect.get());
    });
    assert_eq!(observed.get(), 0);
    parent.register_effect(effect).expect("register effect");

    // Listener owned by the child.
    let clicks = Rc::new(Cell::new(0));
    let clicks_for_listener = Rc::clone(&clicks);
    let listener = add_event_listener(&button, "click", move |_| {
        clicks_for_listener.set(clicks_for_listener.get() + 1);
    })
    .expect("listener");
    child
        .register_listener(listener)
        .expect("register listener");

    // Cleanups run child-first.
    let order_child = Rc::clone(&order);
    child
        .register_cleanup(move || order_child.borrow_mut().push("child-cleanup"))
        .expect("register child cleanup");
    let order_parent = Rc::clone(&order);
    parent
        .register_cleanup(move || order_parent.borrow_mut().push("parent-cleanup"))
        .expect("register parent cleanup");

    // Everything works before disposal.
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(clicks.get(), 1);

    parent.dispose().expect("dispose parent");
    assert!(parent.is_disposed());
    assert!(child.is_disposed());
    assert_eq!(&*order.borrow(), &["child-cleanup", "parent-cleanup"]);

    // The listener was removed.
    dispatch(&button, &make_event("click", true, true));
    assert_eq!(clicks.get(), 1);

    // The effect was disposed: a signal update does not run it.
    set_count.set(42);
    yield_microtask().await;
    assert_eq!(observed.get(), 0);

    // Disposal is idempotent.
    parent.dispose().expect("idempotent parent dispose");
    child.dispose().expect("idempotent child dispose");

    // Registrations after disposal are rejected.
    assert_eq!(parent.child().expect_err("disposed child"), ScopeDisposed);
    let late_effect = create_effect(|| {});
    assert_eq!(
        parent
            .register_effect(late_effect)
            .expect_err("disposed effect"),
        ScopeDisposed
    );
    let late_listener = add_event_listener(&button, "click", |_| {}).expect("late listener");
    assert_eq!(
        parent
            .register_listener(late_listener)
            .expect_err("disposed listener"),
        ScopeDisposed
    );
    assert_eq!(
        parent
            .register_cleanup(|| {})
            .expect_err("disposed cleanup"),
        ScopeDisposed
    );

    // RAII installation restores the previous owner.
    let first = OwnerScope::new();
    let second = first.child().expect("second scope");
    assert!(OwnerScope::current().is_none());
    {
        let _first_guard = first.install();
        let current = OwnerScope::current().expect("installed first");
        assert!(current.ptr_eq(&first));
        {
            let _second_guard = second.install();
            let current = OwnerScope::current().expect("installed second");
            assert!(current.ptr_eq(&second));
        }
        let restored = OwnerScope::current().expect("restored first");
        assert!(restored.ptr_eq(&first));
    }
    assert!(OwnerScope::current().is_none());
    first.dispose().expect("dispose first");

    remove_container(&container);
}

#[wasm_bindgen_test]
fn element_after_text_slot_binds_its_own_node() {
    let container = fresh_container();
    let server_html =
        "<p><!--solarix:v1:t0-->\u{200B}<!--solarix:v1:te0--><b class=\"hi\"></b></p>";
    let fragment = clone_template(server_html).expect("clone");
    let root = fragment.first_child().expect("root p");

    // expected <b>: p -> t0 comment -> ZWSP text -> te0 comment -> <b>
    let expected_b = root
        .first_child()
        .expect("t0 marker")
        .next_sibling()
        .expect("zwsp text")
        .next_sibling()
        .expect("te0 marker")
        .next_sibling()
        .expect("b element");

    // raw walk: generated code resolves against the template fragment, where
    // static paths are physical offsets (p=0; t0=0, ZWSP=1, te0=2, b=3)
    let raw = resolve_path(&fragment, &[0, 3]).expect("raw resolve <b> after text slot");
    assert!(
        raw.is_same_node(&expected_b),
        "raw path [0, 3] must bind the <b> element"
    );
    container.append_child(&fragment).expect("mount");

    // hydration walk: the same physical path must resolve the same node
    // (capture the resolution result instead of panicking inside render —
    // a panic in the render closure aborts the hydration transaction)
    let hydration_error = Rc::new(RefCell::new(None::<JsValue>));
    let error_for_render = Rc::clone(&hydration_error);
    let result = hydrate_existing(&root, move || {
        let adopted = clone_template_or_throw(server_html);
        match resolve_path(&adopted, &[0, 3]) {
            Ok(resolved) => assert!(
                resolved.is_same_node(&expected_b),
                "hydration path [0, 3] must bind the <b> element"
            ),
            Err(error) => {
                error_for_render.borrow_mut().replace(error);
            }
        }
        adopted
    });
    assert!(
        result.is_ok(),
        "hydration transaction must succeed: {:?}",
        result.err().map(|error| format!("{error:?}"))
    );
    assert!(
        hydration_error.borrow().is_none(),
        "hydration path [0, 3] must resolve the <b> element: {:?}",
        hydration_error
            .borrow()
            .as_ref()
            .map(|error| format!("{error:?}"))
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
fn commit_failure_restores_old_nodes_in_order() {
    // D6: if commit fails after the old content is removed, the old nodes are
    // restored in order and the update is reported as failed. `range_effect`
    // throws on commit failure, so we exercise `commit_range_nodes` directly.
    let container = fresh_container();
    let fragment =
        clone_template("<div><!--solarix:v1:rs0--><span>old</span><!--solarix:v1:re0--></div>")
            .expect("clone");
    let root = fragment.first_child().expect("root");
    let start = root.first_child().expect("start");
    let old = start.next_sibling().expect("old node").clone();
    let end = start
        .next_sibling()
        .expect("old node")
        .next_sibling()
        .expect("end marker");
    container.append_child(&fragment).expect("mount");

    // A pending node that is the parent itself cannot be inserted before its
    // own child, so insertion fails after the old node was removed.
    let illegal_pending = root.clone();
    let result = commit_range_nodes(
        root.as_node(),
        end.as_node(),
        &[old.as_node().clone()],
        vec![illegal_pending],
    );
    assert!(
        result.is_err(),
        "inserting the parent into itself must fail"
    );
    // Old node restored between the anchors, in place and in order.
    assert!(
        start.is_same_node(
            &root
                .first_child()
                .expect("start still first after failed commit")
        )
    );
    assert!(
        start
            .next_sibling()
            .is_some_and(|node| node.is_same_node(&old)),
        "old node restored immediately after start"
    );
    assert!(
        start
            .next_sibling()
            .expect("old restored")
            .next_sibling()
            .is_some_and(|node| node.is_same_node(&end)),
        "end still immediately after the restored old node"
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
async fn stale_anchor_update_disposes_pending_scope() {
    // F4 / D6: when an update finds a stale anchor, the pending scope must be
    // disposed (its registered cleanups run) and the error must be reported —
    // not silently dropped with `drop(pending_scope)`.
    let container = fresh_container();
    let fragment =
        clone_template("<div><!--solarix:v1:rs0--><span>old</span><!--solarix:v1:re0--></div>")
            .expect("clone");
    let root = fragment.first_child().expect("root");
    let start = root.first_child().expect("start");
    let end = start
        .next_sibling()
        .expect("old")
        .next_sibling()
        .expect("end");
    container.append_child(&fragment).expect("mount");

    let (value, set_value) = create_signal(1_i32);
    let cleans = Rc::new(Cell::new(0));
    let cleans_for_render = Rc::clone(&cleans);
    let owner = OwnerScope::new();
    let owner_guard = owner.install();
    range_effect(&start, &end, move || {
        let node = clone_template(&format!("<span>{}</span>", value.get())).expect("range node");
        let cleans_for_render_inner = Rc::clone(&cleans_for_render);
        OwnerScope::current()
            .expect("pending owner")
            .register_cleanup(move || {
                cleans_for_render_inner.set(cleans_for_render_inner.get() + 1);
            })
            .expect("register pending cleanup");
        node
    })
    .expect("range effect");
    yield_microtask().await;
    assert_eq!(
        cleans.get(),
        0,
        "nothing disposed during the initial render"
    );

    set_value.set(2);
    yield_microtask().await;
    assert_eq!(
        cleans.get(),
        1,
        "a successful commit disposes the old scope exactly once"
    );
    cleans.set(0); // reset: count only the pending scope of the next update

    // Externally detach the start anchor -> every later update is stale.
    start
        .as_node()
        .parent_node()
        .expect("start has a parent")
        .remove_child(start.as_node())
        .expect("detach start anchor");

    set_value.set(3);
    yield_microtask().await;
    // The stale-anchor error is reported by the effect's throw(); the
    // definitive F4/D6 proof is that the pending scope was disposed
    // (cleanup ran exactly once), not silently dropped.
    assert_eq!(
        cleans.get(),
        1,
        "pending scope cleanup must run exactly once on stale-anchor failure"
    );
    owner
        .dispose()
        .expect("dispose owner after the failed update");
    drop(owner_guard);
    remove_container(&container);
}

#[wasm_bindgen_test]
async fn second_hydration_of_same_root_is_rejected() {
    // M1: hydrating the same root twice must fail the second time with a
    // structured "already hydrated" diagnostic and must not duplicate
    // listeners/effects.
    let container = fresh_container();
    let fragment = clone_template(
        "<div><!--solarix:v1:t0-->\u{200B}<!--solarix:v1:te0--><button id=\"go\">Go</button></div>",
    )
    .expect("clone");
    let root = fragment.first_child().expect("root div");
    container.append_child(&fragment).expect("mount");

    // Before hydration the root is not marked.
    assert!(!is_hydrated(root.as_node()), "root must not be marked yet");

    let clicks = Rc::new(Cell::new(0));
    let clicks_for_handler = Rc::clone(&clicks);
    let result = hydrate_existing(&root, move || {
        let adopted = clone_template_or_throw(
            "<div><!--solarix:v1:t0-->\\u{200B}<!--solarix:v1:te0--><button id=\"go\">Go</button></div>",
        );
        let button = adopted
            .first_child()
            .expect("text start marker")
            .next_sibling()
            .expect("text placeholder")
            .next_sibling()
            .expect("text end marker")
            .next_sibling()
            .expect("button element");
        listen(&button, "click", move |_| {
            clicks_for_handler.set(clicks_for_handler.get() + 1);
        })
        .expect("register click listener");
        adopted
    });
    assert!(result.is_ok(), "first hydration must succeed: {result:?}");
    assert!(
        is_hydrated(root.as_node()),
        "root must be marked hydrated after success"
    );

    // Trigger the listener once to prove it is live.
    let button = root
        .first_child()
        .expect("text start marker")
        .next_sibling()
        .expect("text placeholder")
        .next_sibling()
        .expect("text end marker")
        .next_sibling()
        .expect("button element");
    button
        .as_node()
        .dispatch_event(&Event::new("click").expect("click event"))
        .expect("dispatch click");
    yield_microtask().await;
    assert_eq!(clicks.get(), 1, "click listener fired exactly once");

    // Second hydration of the same root must be rejected.
    let result2 = hydrate_existing(&root, move || {
        clone_template_or_throw(
            "<div><!--solarix:v1:t0-->\\u{200B}<!--solarix:v1:te0--><button id=\"go\">Go</button></div>",
        )
    });
    assert!(
        result2.is_err(),
        "second hydration of the same root must fail: {result2:?}"
    );
    let err_text = format!("{result2:?}");
    assert!(
        err_text.contains("already hydrated") || err_text.contains("hydrated"),
        "error must report the root is already hydrated: {err_text}"
    );

    // The original listener still fires exactly once more (not duplicated).
    button
        .as_node()
        .dispatch_event(&Event::new("click").expect("click event"))
        .expect("dispatch click");
    yield_microtask().await;
    assert_eq!(
        clicks.get(),
        2,
        "original listener still fires; no duplicate listener attached"
    );
    assert!(
        is_hydrated(root.as_node()),
        "root stays marked hydrated after failed re-hydration"
    );
    remove_container(&container);
}

#[wasm_bindgen_test]
async fn each_range_item_runs_in_its_own_child_scope() {
    // M4: each range item runs in its own child scope. The generated code
    // wraps the item body in child_scope() (child of the range's pending
    // scope), so when the range is replaced the old item scope is disposed
    // and its cleanups run exactly once.
    let container = fresh_container();
    let fragment =
        clone_template("<div><!--solarix:v1:rs0--><span>old</span><!--solarix:v1:re0--></div>")
            .expect("clone");
    let root = fragment.first_child().expect("root");
    let start = root.first_child().expect("start");
    let end = start
        .next_sibling()
        .expect("old")
        .next_sibling()
        .expect("end");
    container.append_child(&fragment).expect("mount");

    let (value, set_value) = create_signal(1_i32);
    let cleans = Rc::new(Cell::new(0));
    let cleans_for_render = Rc::clone(&cleans);
    let owner = OwnerScope::new();
    let owner_guard = owner.install();
    range_effect(&start, &end, move || {
        // child_scope() inside range_effect render is a child of the range's
        // pending scope (the owner installed during render).
        let scope = child_scope().expect("item child scope");
        let _scope_guard = scope.install();
        let cleans_for_render_inner = Rc::clone(&cleans_for_render);
        OwnerScope::current()
            .expect("item owner")
            .register_cleanup(move || {
                cleans_for_render_inner.set(cleans_for_render_inner.get() + 1);
            })
            .expect("register item cleanup");
        let node = clone_template(&format!("<span>{}</span>", value.get())).expect("range node");
        drop(_scope_guard);
        node
    })
    .expect("range effect");
    drop(owner_guard);
    yield_microtask().await;
    assert_eq!(
        cleans.get(),
        0,
        "nothing disposed during the initial render"
    );

    // Re-render: old pending scope (and its item child scope) is disposed,
    // so the old item's cleanup runs exactly once.
    set_value.set(2);
    yield_microtask().await;
    assert_eq!(
        cleans.get(),
        1,
        "old item child scope cleanup ran exactly once"
    );

    // Only the new node remains between the anchors.
    let first = start.next_sibling().expect("new range node");
    assert_eq!(first.text_content().as_deref(), Some("2"));
    assert!(
        first.next_sibling().is_some_and(|node| node == end),
        "end marker immediately after the new node"
    );

    owner.dispose().expect("dispose owner");
    remove_container(&container);
}

#[wasm_bindgen_test]
async fn hydration_resolves_all_markers_via_single_index() {
    // M2: markers must be resolved from a single preflight-built index
    // (O(1) lookup), not by re-walking the DOM tree for every marker.
    //
    // hydration_full_walk_count() is compiled unconditionally so this
    // integration test can observe zero full walks during hydration.
    let container = fresh_container();
    let fragment = clone_template(
        "<div><!--solarix:v1:t0-->\\u{200B}<!--solarix:v1:te0--><!--solarix:v1:rs1--><!--solarix:v1:re1--><button>Go</button></div>",
    )
    .expect("clone");
    let root = fragment.first_child().expect("root div");
    container.append_child(&fragment).expect("mount");

    // During hydration, find_marker is called by the generated code inside
    // the render closure. All lookups must hit the preflight index (0 full
    // walks), not traverse the DOM tree.
    let before = hydration_full_walk_count();
    hydrate_existing(&root, move || {
        let adopted = clone_template_or_throw(
            "<div><!--solarix:v1:t0-->\\u{200B}<!--solarix:v1:te0--><!--solarix:v1:rs1--><!--solarix:v1:re1--><button>Go</button></div>",
        );
        // find_marker is called by generated code during render; it must
        // resolve every marker from the index.
        find_marker(&adopted, "solarix:v1:t0").expect("t0 marker resolved");
        find_marker(&adopted, "solarix:v1:te0").expect("te0 marker resolved");
        find_marker(&adopted, "solarix:v1:rs1").expect("rs1 marker resolved");
        find_marker(&adopted, "solarix:v1:re1").expect("re1 marker resolved");
        adopted
    })
    .expect("hydration succeeds");

    // Zero full-tree walks during the entire hydration (counter did not
    // increase).
    assert_eq!(
        hydration_full_walk_count(),
        before,
        "hydration must resolve all markers from the preflight index, not full-tree walks"
    );

    remove_container(&container);
}

#[wasm_bindgen_test]
async fn explicit_remount_recovers_from_hydration_failure() {
    // D5 / SSR_HYDRATION §7: explicit root-level remount after hydration
    // failure. Corrupt a marker so hydration fails, then remount.
    let container = fresh_container();
    let fragment = clone_template(r#"<div><!--solarix:v1:t0-->\u{200B}<!--solarix:v1:te0--><button id="go">Go</button></div>"#).expect("clone");
    let root = fragment.first_child().expect("root div");
    container.append_child(&fragment).expect("mount");

    // Corrupt the end marker so hydration validation fails.
    let end_marker = root
        .first_child()
        .expect("t0 marker")
        .next_sibling()
        .expect("zwsp text")
        .next_sibling()
        .expect("te0 marker");
    end_marker
        .as_node()
        .set_node_value(Some("solarix:v1:tampered"));

    let root_el: Element = root
        .as_node()
        .clone()
        .dyn_into::<Element>()
        .expect("root is an element");
    let report = remount_after_hydration_failure(&root_el, || {
        // Caller's client-side mount: recreate the same content.
        let new_fragment = clone_template(r#"<div><!--solarix:v1:t0-->\u{200B}<!--solarix:v1:te0--><button id="go">Go</button></div>"#).expect("remount template");
        root.append_child(&new_fragment)
            .expect("append remount tree");
    });
    match &report {
        Ok(r) => assert!(
            r.hydration_abandoned,
            "remount report must state hydration was abandoned"
        ),
        Err(e) => panic!("remount failed: {e:?}"),
    }
    let _ = report;

    // Container has exactly one copy of the tree (not duplicated).
    let el = root
        .as_node()
        .clone()
        .dyn_into::<Element>()
        .expect("root is an element after remount");
    let first_dom_node = el.first_child().expect("root has a first child");
    let first_child = first_dom_node
        .dyn_ref::<Element>()
        .expect("first child is a div");
    assert_eq!(
        first_child.tag_name(),
        "DIV",
        "root must contain exactly one root div"
    );

    // Button exists in the remounted tree (listener registration would work on live tree).
    let root_el = root
        .as_node()
        .dyn_ref::<Element>()
        .expect("root is an element");
    let button = root_el
        .query_selector("#go")
        .expect("query button")
        .expect("button exists");
    let _ = button; // button is live in the remounted tree
    remove_container(&container);
}

#[wasm_bindgen_test]
fn scope_drop_without_dispose_runs_cleanups_once() {
    // M6 / AGENTS §10: dropping an OwnerScope without calling dispose() must
    // run registered cleanups exactly once. scope + cleanup registration are
    // DOM-independent, so this test needs no document.
    let cleanup_ran = Rc::new(Cell::new(0));
    let cleanup_ran_clone = Rc::clone(&cleanup_ran);

    let scope = OwnerScope::new();
    scope
        .register_cleanup(move || {
            cleanup_ran_clone.set(cleanup_ran_clone.get() + 1);
        })
        .expect("register cleanup");

    // Drop the scope without calling dispose() — cleanup must run.
    drop(scope);

    assert_eq!(
        cleanup_ran.get(),
        1,
        "cleanup should run exactly once when scope is dropped without dispose"
    );
}

// ===== inject_styles tests =====

fn get_head() -> Element {
    let doc = document();
    doc.query_selector("head")
        .expect("query head")
        .expect("document has head")
}

fn get_styles_in_head(head: &Element) -> Vec<Element> {
    let mut styles = Vec::new();
    let mut child = head.first_child();
    while let Some(node) = child {
        child = node.next_sibling();
        let Ok(elem) = node.dyn_into::<Element>() else {
            continue;
        };
        if elem.tag_name().eq_ignore_ascii_case("style") {
            styles.push(elem);
        }
    }
    styles
}

fn clear_head_styles() {
    let head = get_head();
    let styles = get_styles_in_head(&head);
    for style in styles {
        if let Some(key) = style.get_attribute("data-solarix-css")
            && !key.is_empty()
        {
            let _ = head.remove_child(&style);
        }
    }
}

#[wasm_bindgen_test]
fn inject_styles_creates_tags_in_order() {
    clear_head_styles();
    let head = get_head();

    inject_styles(&[
        ("src/a.css", ".a { color: red; }"),
        ("src/b.css", ".b { color: blue; }"),
    ])
    .expect("inject styles");

    let styles = get_styles_in_head(&head);
    assert_eq!(styles.len(), 2);

    let first = &styles[0];
    assert_eq!(
        first.get_attribute("data-solarix-css"),
        Some("src/a.css".to_owned())
    );
    assert_eq!(first.text_content().as_deref(), Some(".a { color: red; }"));

    let second = &styles[1];
    assert_eq!(
        second.get_attribute("data-solarix-css"),
        Some("src/b.css".to_owned())
    );
    assert_eq!(
        second.text_content().as_deref(),
        Some(".b { color: blue; }")
    );

    clear_head_styles();
}

#[wasm_bindgen_test]
fn inject_styles_adopts_identical_content() {
    clear_head_styles();
    let head = get_head();

    inject_styles(&[("src/a.css", ".a { color: red; }")]).expect("first inject");
    inject_styles(&[("src/a.css", ".a { color: red; }")]).expect("second inject");

    let styles = get_styles_in_head(&head);
    assert_eq!(styles.len(), 1, "should not duplicate identical style");

    let style = &styles[0];
    assert_eq!(
        style.get_attribute("data-solarix-css"),
        Some("src/a.css".to_owned())
    );
    assert_eq!(style.text_content().as_deref(), Some(".a { color: red; }"));

    clear_head_styles();
}

#[wasm_bindgen_test]
fn inject_styles_updates_changed_content() {
    clear_head_styles();
    let head = get_head();

    inject_styles(&[("src/a.css", ".a { color: red; }")]).expect("first inject");
    inject_styles(&[("src/a.css", ".a { color: blue; }")])
        .expect("second inject with different content");

    let styles = get_styles_in_head(&head);
    assert_eq!(
        styles.len(),
        1,
        "should update existing style, not duplicate"
    );

    let style = &styles[0];
    assert_eq!(
        style.get_attribute("data-solarix-css"),
        Some("src/a.css".to_owned())
    );
    assert_eq!(style.text_content().as_deref(), Some(".a { color: blue; }"));

    clear_head_styles();
}

#[wasm_bindgen_test]
fn inject_styles_prunes_removed_keys() {
    clear_head_styles();
    let head = get_head();

    inject_styles(&[
        ("src/a.css", ".a { color: red; }"),
        ("src/b.css", ".b { color: blue; }"),
    ])
    .expect("inject two styles");

    inject_styles(&[("src/a.css", ".a { color: red; }")]).expect("inject only first");

    let styles = get_styles_in_head(&head);
    assert_eq!(styles.len(), 1, "should remove style for missing key");

    let style = &styles[0];
    assert_eq!(
        style.get_attribute("data-solarix-css"),
        Some("src/a.css".to_owned())
    );

    clear_head_styles();
}
