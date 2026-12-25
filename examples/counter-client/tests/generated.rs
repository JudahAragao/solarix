#![cfg(target_arch = "wasm32")]

use solarix_dom::DomNode;
use wasm_bindgen::JsValue;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
use web_sys::{Document, Event, EventInit, Node};

use solarix_example_counter_client::Counter;

wasm_bindgen_test_configure!(run_in_browser);

fn document() -> Document {
    web_sys::window().expect("window").document().expect("document")
}

fn event(node: &DomNode, name: &str) {
    let init = EventInit::new();
    init.set_bubbles(true);
    let event = Event::new_with_event_init_dict(name, &init).expect("event");
    node.as_node().dispatch_event(&event).expect("dispatch");
}

#[wasm_bindgen_test]
async fn generated_counter_mounts_and_updates_one_text_slot() {
    let document = document();
    let container = DomNode::from_node(
        document
            .create_element("section")
            .expect("container")
            .dyn_into::<Node>()
            .expect("node"),
    );
    document
        .body()
        .expect("body")
        .append_child(container.as_node())
        .expect("attach container");
    let rendered = Counter();
    container.append_child(&rendered).expect("mount");
    let root = container.first_child().expect("root");
    let paragraph = root.first_child().expect("paragraph");
    let button = paragraph.next_sibling().expect("button");
    assert_eq!(paragraph.text_content().as_deref(), Some("0"));

    event(&button, "click");
    wasm_bindgen_futures::JsFuture::from(js_sys::Promise::resolve(&JsValue::UNDEFINED))
        .await
        .expect("microtask");
    assert_eq!(paragraph.text_content().as_deref(), Some("1"));
}
