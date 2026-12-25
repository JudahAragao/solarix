#![cfg(target_arch = "wasm32")]

use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;
use web_sys::{Event, EventInit, EventTarget};

use solarix_dom::DomNode;
use solarix_example_client::SSR_PAGE_HTML;

wasm_bindgen_test_configure!(run_in_browser);

fn document() -> web_sys::Document {
    web_sys::window()
        .expect("window")
        .document()
        .expect("document")
}
async fn yield_microtask() {
    JsFuture::from(js_sys::Promise::resolve(&JsValue::UNDEFINED))
        .await
        .expect("microtask");
}
#[wasm_bindgen_test]
async fn generated_page_hydrates_before_activating_listener() {
    let container = document().create_element("div").expect("container");
    container.set_inner_html(SSR_PAGE_HTML);
    document()
        .body()
        .expect("body")
        .append_child(&container)
        .expect("mount");

    let root = DomNode::from_node(container.first_child().expect("SSR root"));
    let adopted = solarix_example_client::hydrate_root(&root).expect("hydrate");
    assert!(adopted.is_same_node(&root));
    assert_eq!(root.text_content().as_deref(), Some("SolarixInside0IdleAdd"));

    let button = root
        .as_node()
        .dyn_ref::<web_sys::Element>()
        .expect("main element")
        .query_selector("button")
        .expect("query button")
        .expect("button");
    let event = Event::new_with_event_init_dict("click", &EventInit::new()).expect("event");
    button
        .dyn_ref::<EventTarget>()
        .expect("event target")
        .dispatch_event(&event)
        .expect("dispatch");
    yield_microtask().await;
    assert_eq!(root.text_content().as_deref(), Some("SolarixInside1ActiveAdd"));

    container
        .parent_node()
        .expect("body")
        .remove_child(&container)
        .expect("remove");
}
#[wasm_bindgen_test]
fn generated_hydration_rejects_structure_before_activation() {
    let container = document().create_element("div").expect("container");
    let mismatch = SSR_PAGE_HTML.replace("<main>", "<section>");
    container.set_inner_html(&mismatch);
    document()
        .body()
        .expect("body")
        .append_child(&container)
        .expect("mount");

    let root = DomNode::from_node(container.first_child().expect("SSR root"));
    assert!(solarix_example_client::hydrate_root(&root).is_err());

    let button = root
        .as_node()
        .dyn_ref::<web_sys::Element>()
        .expect("section element")
        .query_selector("button")
        .expect("query button")
        .expect("button");
    let event = Event::new_with_event_init_dict("click", &EventInit::new()).expect("event");
    button
        .dyn_ref::<EventTarget>()
        .expect("event target")
        .dispatch_event(&event)
        .expect("dispatch");
    assert_eq!(root.text_content().as_deref(), Some("SolarixInside0IdleAdd"));

    container
        .parent_node()
        .expect("body")
        .remove_child(&container)
        .expect("remove");
}

#[wasm_bindgen_test]
fn generated_hydration_returns_error_for_nested_component_mismatch() {
    let container = document().create_element("div").expect("container");
    let mismatch = SSR_PAGE_HTML.replace(
        "<section class=\"shell\">",
        "<div class=\"shell\">",
    );
    container.set_inner_html(&mismatch);
    document()
        .body()
        .expect("body")
        .append_child(&container)
        .expect("mount");

    let root = DomNode::from_node(container.first_child().expect("SSR root"));
    let error = solarix_example_client::hydrate_root(&root).expect_err("nested mismatch");
    assert!(error.as_string().unwrap_or_default().contains("hydration"));

    container
        .parent_node()
        .expect("body")
        .remove_child(&container)
        .expect("remove");
}
