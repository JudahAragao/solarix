#![cfg(target_arch = "wasm32")]

use solarix_dom::DomNode;

const PAGE_TEMPLATE: &str = include_str!(concat!(env!("OUT_DIR"), "/page_template.html"));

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
