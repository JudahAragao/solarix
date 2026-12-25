#![cfg(target_arch = "wasm32")]

use solarix_dom::DomNode;

const PAGE_TEMPLATE: &str =
    "<main><h1>Solarix</h1><!--solarix:v1:rs0--><!--solarix:v1:re0--><p><!--solarix:v1:t1-->\u{200b}<!--solarix:v1:te1--></p><!--solarix:v1:rs2--><!--solarix:v1:re2--><button>Add</button></main>";

pub const SSR_PAGE_HTML: &str = include_str!(concat!(env!("OUT_DIR"), "/ssr_page.html"));

pub fn render() -> DomNode {
    solarix_example_ui::Page()
}

/// Validates and activates the generated page against the existing SSR root.
/// Generated effects/listeners are attached only after the template and marker
/// structure have passed strict validation.
pub fn hydrate_root(root: &DomNode) -> Result<DomNode, wasm_bindgen::JsValue> {
    solarix_dom::hydrate_existing_with_template(root, PAGE_TEMPLATE, solarix_example_ui::Page)
}
