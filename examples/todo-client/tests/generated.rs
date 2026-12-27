#![cfg(target_arch = "wasm32")]

use std::rc::Rc;

use solarix_dom::DomNode;
use solarix_reactivity::create_signal;
use wasm_bindgen::JsValue;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;
use web_sys::{Document, Node};

use solarix_example_todo_client::{Todo, TodoList, TodoListProps};

wasm_bindgen_test_configure!(run_in_browser);

fn document() -> Document {
    web_sys::window().expect("window").document().expect("document")
}

#[wasm_bindgen_test]
async fn generated_todo_list_renders_iteration_order() {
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
    let (items, set_items) = create_signal(Rc::new(vec![
        Todo { text: "One".to_owned(), completed: false },
        Todo { text: "Two".to_owned(), completed: true },
    ]));
    let rendered = TodoList(TodoListProps { items });
    container.append_child(&rendered).expect("mount list");
    assert_eq!(container.text_content().as_deref(), Some("OneTwo"));
    let list = container.first_child().expect("list");
    let start = list.first_child().expect("range start");
    let first = start.next_sibling().expect("first item");
    let second = first.next_sibling().expect("second item");
    assert_eq!(first.text_content().as_deref(), Some("One"));
    assert_eq!(second.text_content().as_deref(), Some("Two"));

    set_items.set(Rc::new(vec![Todo {
        text: "Three".to_owned(),
        completed: false,
    }]));
    JsFuture::from(js_sys::Promise::resolve(&JsValue::UNDEFINED))
        .await
        .expect("microtask");
    assert_eq!(container.text_content().as_deref(), Some("Three"));
}
