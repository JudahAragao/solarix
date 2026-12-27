use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../ui/src/page.rsx");
    println!("cargo:rerun-if-changed=../client/src/lib.rs");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));

    // Generate SSR fixture for the server crate to embed.
    let ssr_html = solarix_example_server::render_page();
    fs::write(out_dir.join("ssr_page.html"), &ssr_html)
        .expect("write SSR page fixture");

    // -----------------------------------------------------------------
    // Generate the hydration template from the actual SSR output. Text slots
    // receive their dedicated placeholder text node. Dynamic ranges are empty
    // in the static template, while component ranges retain their static root
    // structure and recursively normalized child ranges.
    // -----------------------------------------------------------------
    let rsx_source = fs::read_to_string("../ui/src/page.rsx")
        .expect("read page.rsx");

    let client_output = solarix_compiler::compile(&rsx_source, "page.rsx", solarix_compiler::Target::Client)
        .expect("compile page.rsx for client");

    let component_ids = marker_ids_after(&client_output, "component_range(&__solarix_rs_");
    let page_template = normalize_ssr_template(&ssr_html, &component_ids);
    fs::write(out_dir.join("page_template.html"), page_template)
        .expect("write generated hydration template");
}

fn marker_ids_after(source: &str, needle: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut rest = source;
    while let Some(index) = rest.find(needle) {
        let after = &rest[index + needle.len()..];
        let id: String = after.chars().take_while(char::is_ascii_digit).collect();
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
        rest = after;
    }
    ids
}

fn normalize_ssr_template(source: &str, component_ids: &[String]) -> String {
    normalize_segment(source, component_ids)
}

fn normalize_segment(source: &str, component_ids: &[String]) -> String {
    let mut output = String::new();
    let mut cursor = 0;
    while let Some(relative) = source[cursor..].find("<!--solarix:v1:") {
        let start = cursor + relative;
        output.push_str(&source[cursor..start]);
        let Some(marker_end) = source[start..].find("-->").map(|end| start + end + 3) else {
            panic!("SSR marker is unterminated at byte {start}");
        };
        let marker = &source[start + 4..marker_end - 3];
        if let Some(id) = marker.strip_prefix("solarix:v1:t") {
            let end_marker = format!("<!--solarix:v1:te{id}-->");
            let content_start = marker_end;
            let Some(end_relative) = source[content_start..].find(&end_marker) else {
                panic!("text marker {marker} has no end marker");
            };
            output.push_str(&source[start..marker_end]);
            output.push('\u{200b}');
            output.push_str(&end_marker);
            cursor = content_start + end_relative + end_marker.len();
            continue;
        }
        if let Some(id) = marker.strip_prefix("solarix:v1:rs") {
            let end_marker = format!("<!--solarix:v1:re{id}-->");
            let content_start = marker_end;
            let Some(end_relative) = source[content_start..].find(&end_marker) else {
                panic!("range marker {marker} has no end marker");
            };
            let content_end = content_start + end_relative;
            output.push_str(&source[start..marker_end]);
            if component_ids.iter().any(|component_id| component_id == id) {
                output.push_str(&normalize_segment(&source[content_start..content_end], component_ids));
            }
            output.push_str(&end_marker);
            cursor = content_end + end_marker.len();
            continue;
        }
        output.push_str(&source[start..marker_end]);
        cursor = marker_end;
    }
    output.push_str(&source[cursor..]);
    output
}
