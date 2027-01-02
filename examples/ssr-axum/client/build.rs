use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../ui/src/page.rs");
    println!("cargo:rerun-if-changed=../client/src/lib.rs");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));

    let ssr_html = solarix_example_server::render_page();
    fs::write(out_dir.join("ssr_page.html"), &ssr_html).expect("write SSR page fixture");

    // Each `rsx!` template has its own slot ID space. The root page template
    // has one child component (`Shell`) at slot 0. Component ranges retain
    // their static root structure; dynamic ranges inside the component
    // template are emptied.
    let component_ids = vec!["0".to_owned()];
    let page_template = normalize_ssr_template(&ssr_html, &component_ids);
    fs::write(out_dir.join("page_template.html"), page_template)
        .expect("write generated hydration template");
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
            let start_marker = format!("<!--solarix:v1:rs{id}-->");
            let end_marker = format!("<!--solarix:v1:re{id}-->");
            let content_start = marker_end;
            let content_end = find_matching_range_end(source, content_start, &start_marker, &end_marker)
                .unwrap_or_else(|| panic!("range marker {marker} has no end marker"));
            output.push_str(&source[start..marker_end]);
            if component_ids.iter().any(|component| component == id) {
                // Inside a component template IDs belong to that component's
                // own template; this example has no nested child components.
                output.push_str(&normalize_segment(
                    &source[content_start..content_end],
                    &[],
                ));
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

fn find_matching_range_end(
    source: &str,
    mut cursor: usize,
    start_marker: &str,
    end_marker: &str,
) -> Option<usize> {
    let mut depth = 1usize;
    loop {
        let next_start = source[cursor..].find(start_marker).map(|offset| cursor + offset);
        let next_end = source[cursor..].find(end_marker).map(|offset| cursor + offset);
        match (next_start, next_end) {
            (Some(start), Some(end)) if start < end => {
                depth += 1;
                cursor = start + start_marker.len();
            }
            (_, Some(end)) => {
                depth -= 1;
                if depth == 0 {
                    return Some(end);
                }
                cursor = end + end_marker.len();
            }
            (_, None) => return None,
        }
    }
}
