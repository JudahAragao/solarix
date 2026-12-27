#![cfg(target_arch = "wasm32")]

use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;
use web_sys::{Document, Event, EventInit, EventTarget, HtmlInputElement, Node};

use solarix_dom::DomNode;
use solarix_example_form_client::Form;

wasm_bindgen_test_configure!(run_in_browser);

fn document() -> Document {
    web_sys::window().expect("window").document().expect("document")
}

#[wasm_bindgen_test]
async fn generated_form_uses_typed_value_property() {
    let container = DomNode::from_node(
        document()
            .create_element("section")
            .expect("container")
            .dyn_into::<Node>()
            .expect("node"),
    );
    document()
        .body()
        .expect("body")
        .append_child(container.as_node())
        .expect("mount container");
    let rendered = Form();
    container.append_child(&rendered).expect("mount form");
    let form = container.first_child().expect("form");
    let input = form.first_child().expect("input");
    let paragraph = input.next_sibling().expect("paragraph");
    let input_element = input
        .as_node()
        .clone()
        .dyn_into::<HtmlInputElement>()
        .expect("input element");
    assert_eq!(input_element.value(), "");
    let event = Event::new_with_event_init_dict("input", &EventInit::new()).expect("event");
    input
        .as_node()
        .dyn_ref::<EventTarget>()
        .expect("event target")
        .dispatch_event(&event)
        .expect("dispatch");
    JsFuture::from(js_sys::Promise::resolve(&JsValue::UNDEFINED))
        .await
        .expect("microtask");
    assert_eq!(input_element.value(), "updated");
    assert_eq!(paragraph.text_content().as_deref(), Some("Hello, updated"));
}
