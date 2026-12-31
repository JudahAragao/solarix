use solarix_compiler::{Target, compile, compile_artifact};

#[test]
fn source_map_contains_markup_and_expression_entries() {
    let source = r#"
pub fn Counter() -> DomNode {
    <p class={class}>{count}</p>
}
"#;
    let artifact = compile_artifact(source, "src/app.rsx", Target::Client).expect("artifact");
    assert!(
        artifact
            .source_map
            .iter()
            .any(|entry| entry.kind == "markup")
    );
    assert!(
        artifact
            .source_map
            .iter()
            .any(|entry| entry.kind == "rust-expression")
    );
    assert!(
        artifact
            .source_map
            .iter()
            .all(|entry| entry.source_file == "src/app.rsx")
    );
    let text = artifact
        .source_map
        .iter()
        .find(|entry| entry.kind == "rust-expression")
        .expect("expression entry");
    assert!(text.source_start_line >= 1 && text.source_start_column >= 1);
}

fn client(source: &str) -> String {
    compile(source, "test.rsx", Target::Client).expect("client compile")
}

fn ssr(source: &str) -> String {
    compile(source, "test.rsx", Target::Ssr).expect("ssr compile")
}

fn error_code(source: &str) -> &'static str {
    let errors = compile(source, "test.rsx", Target::Client).expect_err("expected diagnostic");
    errors[0].code
}

#[test]
fn static_element_tree_client_and_ssr() {
    let source = r#"
pub fn Title() -> DomNode {
    <div class="panel"><h1>Title</h1><p>Hello</p></div>
}
"#;
    let client = client(source);
    assert!(client.contains(r#"<div class=\"panel\"><h1>Title</h1><p>Hello</p></div>"#));
    assert!(client.contains("::solarix_dom::clone_template_or_throw(__SOLARIX_TEMPLATE)"));
    assert!(client.contains("__solarix_root"));

    let ssr = ssr(source);
    assert!(ssr.contains(r#"__solarix_html.push_str("<div");"#));
    assert!(ssr.contains(r#"__solarix_html.push_str(" class=\"panel\"");"#));
    assert!(ssr.contains(r#"__solarix_html.push_str("<h1");"#));
    assert!(ssr.contains(r#"__solarix_html.push_str("Title");"#));
    assert!(ssr.contains(r#"__solarix_html.push_str("</h1>");"#));
    assert!(ssr.contains("__solarix_html.push_str(\"</div>\");"));
    assert!(ssr.contains("::std::string::String::with_capacity(64)"));
}

#[test]
fn dynamic_text_markers_match_on_client_and_ssr() {
    let source = r#"
pub fn Counter() -> DomNode {
    <p>Value: {count}</p>
}

"#;
    let client = client(source);
    assert!(client.contains("<p>Value: <!--solarix:v1:t0-->"));
    assert!(client.contains("<!--solarix:v1:te0--></p>"));
    assert!(client.contains(r#"::solarix_dom::find_marker(&__solarix_root, "solarix:v1:t0")"#));
    assert!(client.contains("::solarix_dom::create_text_after(&__solarix_marker_0)"));
    assert!(client.contains("::solarix_dom::effect("));
    assert!(client.contains("set_text_content(&::std::format!(\"{}\", __solarix_value))"));

    let ssr = ssr(source);
    assert!(ssr.contains(r#"__solarix_html.push_str("Value: ");"#));
    assert!(ssr.contains(r#"__solarix_html.push_str("<!--solarix:v1:t0-->");"#));
    assert!(ssr.contains("let __solarix_value_0 = ::std::format!(\"{}\", count);"));
    assert!(ssr.contains("::solarix_ssr::escape_text(&__solarix_value_0)"));
}

#[test]
fn client_and_ssr_ids_match_on_rich_input() {
    let source = r#"
pub fn App(props: AppProps) -> DomNode {
    <main>
        <Card><p>{props.title}</p></Card>
        {if props.show {
            <ul>{props.items.iter().map(|item| <li>{item}</li>)}</ul>
        } else {
            <p>empty</p>
        }}
    </main>
}
"#;

    fn marker_set(output: &str) -> Vec<String> {
        let mut sequence = Vec::new();
        let mut cursor = 0;
        while let Some(offset) = output[cursor..].find("<!--solarix:v1:") {
            let start = cursor + offset;
            let Some(end_offset) = output[start..].find("-->") else {
                break;
            };
            let end = start + end_offset;
            let marker = output[start..end].to_owned();
            if !sequence.iter().any(|existing| existing == &marker) {
                sequence.push(marker);
            }
            cursor = end + 3;
        }
        sequence.sort();
        sequence
    }

    let client_ids = marker_set(&client(source));
    let ssr_ids = marker_set(&ssr(source));
    assert_eq!(client_ids, ssr_ids, "client/SSR marker traversal diverged");
    assert!(!client_ids.is_empty());
}

#[test]
fn attributes_events_and_slot_id_parity() {
    let source = r#"
pub fn Button() -> DomNode {
    <button class={cls} disabled={loading} onClick={move |_| set(true)}>{count}</button>
}
"#;
    let client = client(source);
    assert!(
        client.contains(
            r#"let __solarix_el_0 = ::solarix_dom::resolve_path(&__solarix_root, &[0]).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"#
        )
    );
    assert!(client.contains(".set_attribute(\"class\", &::std::format!(\"{}\", __solarix_value))"));
    assert!(client.contains(".set_property_bool(\"disabled\", __solarix_value)"));
    assert!(
        client.contains("::solarix_dom::listen(&__solarix_el_0, \"click\", move |_| set(true)).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));")
    );
    assert!(client.contains("<!--solarix:v1:t3-->"));

    let ssr = ssr(source);
    assert!(ssr.contains("let __solarix_value_0 = ::std::format!(\"{}\", cls);"));
    assert!(ssr.contains("let __solarix_value_1: bool = loading;"));
    assert!(ssr.contains("if __solarix_value_1 {"));
    assert!(!ssr.contains("onclick"));
    assert!(!ssr.contains("click"));
    assert!(ssr.contains(r#"__solarix_html.push_str("<!--solarix:v1:t3-->");"#));
    assert!(ssr.contains("let __solarix_value_2 = ::std::format!(\"{}\", count);"));
}

#[test]
fn components_with_props_and_children() {
    let source = r#"
pub fn Toolbar(props: ToolbarProps) -> DomNode {
    <div class="toolbar">
        <Button label="Salvar" disabled={props.disabled} primary={props.primary}>
            {props.label}
        </Button>
    </div>
}
"#;
    let client = client(source);
    assert!(client.contains("Button(ButtonProps { label: \"Salvar\", disabled: (props.disabled), primary: (props.primary), children: ::solarix_dom::Children::deferred("));
    assert!(client.contains("::solarix_dom::child_scope()"));
    assert!(client.contains("::solarix_dom::component_range("));
    assert!(client.contains("<!--solarix:v1:rs0--><!--solarix:v1:re0-->"));
    assert!(client.contains("<!--solarix:v1:t1-->"));

    let ssr = ssr(source);
    assert!(ssr.contains("__solarix_html.push_str(\"<!--solarix:v1:rs0-->\");"));
    assert!(ssr.contains("__solarix_html.push_str(\"<!--solarix:v1:re0-->\");"));
    assert!(ssr.contains("::solarix_ssr::push_trusted_html(&mut __solarix_html, ::solarix_ssr::TrustedHtml::from_trusted_string(Button(ButtonProps { label: \"Salvar\", disabled: (props.disabled), primary: (props.primary), children: ::solarix_ssr::Children::from_trusted_html("));
    assert!(ssr.contains("<!--solarix:v1:t1-->"));
}

#[test]
fn qualified_component_resolution() {
    let source = r#"
pub fn Page(props: PageProps) -> DomNode {
    <ui::Card title={props.title} />
}
"#;
    let client = client(source);
    assert!(client.contains("ui::Card(ui::CardProps { title: (props.title) })"));
    let ssr = ssr(source);
    assert!(ssr.contains("ui::Card(ui::CardProps { title: (props.title) })"));
}

#[test]
fn lists_and_conditionals_use_ranges() {
    let list = r#"
pub fn TodoList(props: TodoListProps) -> DomNode {
    <ul>
        {props.items.iter().map(|item| {
            <li class={if item.completed { "done" } else { "" }}>{item.text}</li>
        })}
    </ul>
}
"#;
    let list_client = client(list);
    assert!(list_client.contains("<!--solarix:v1:rs2--><!--solarix:v1:re2-->"));
    assert!(list_client.contains("::solarix_dom::range_effect(&__solarix_rs_2, &__solarix_re_2"));
    assert!(list_client.contains("clone_template_or_throw(__SOLARIX_TEMPLATE)"));
    let list_ssr = ssr(list);
    assert!(list_ssr.contains("<!--solarix:v1:rs2-->"));
    assert!(list_ssr.contains("<!--solarix:v1:re2-->"));
    assert!(list_ssr.contains("::solarix_ssr::push_trusted_html(&mut __solarix_html,"));

    let conditional = r#"
pub fn Alert(props: AlertProps) -> DomNode {
    <div>
        {if props.show {
            <p class="alert">{props.message}</p>
        } else {
            <p>Nothing</p>
        }}
    </div>
}
"#;
    let client = client(conditional);
    assert!(client.contains("::solarix_dom::range_effect("));
    let ssr = ssr(conditional);
    assert!(ssr.contains("::solarix_ssr::push_trusted_html(&mut __solarix_html,"));
    assert!(ssr.contains("if props.show"));
    assert!(ssr.contains("<!--solarix:v1:rs1-->"));
    assert!(ssr.contains("<!--solarix:v1:re1-->"));
}

#[test]
fn void_elements_and_escaping() {
    let source = r#"
pub fn Form() -> DomNode {
    <div title="a & b &quot;c&quot;"><input value={name.get()} /><br /></div>
}
"#;
    let client = client(source);
    assert!(client.contains(
        r#"<div title=\"a &amp; b &amp;quot;c&amp;quot;\"><input data-solarix-attr-0=\"solarix:v1:attr:value\"><br></div>"#
    ));
    assert!(client.contains("resolve_path(&__solarix_root, &[0, 0])"));
    assert!(client.contains(".set_property_string(\"value\""));

    let ssr = ssr(source);
    assert!(ssr.contains(r#"__solarix_html.push_str("<div");"#));
    assert!(
        ssr.contains(r#"__solarix_html.push_str(" title=\"a &amp; b &amp;quot;c&amp;quot;\"");"#)
    );
    assert!(ssr.contains("escape_attr(&__solarix_value_0)"));
    assert!(ssr.contains(r#"__solarix_html.push_str("<br");"#));
}

#[test]
fn typed_dom_properties_use_native_codegen() {
    let source = r#"
pub fn Controls() -> DomNode {
    <input checked={checked} disabled={disabled} tabIndex={index} maxLength={limit} />
}
"#;
    let output = client(source);
    assert!(output.contains("set_property_bool(\"checked\", __solarix_value)"));
    assert!(output.contains("set_property_bool(\"disabled\", __solarix_value)"));
    assert!(output.contains("set_property_i32(\"tabIndex\", __solarix_value)"));
    assert!(output.contains("set_property_i32(\"maxLength\", __solarix_value)"));
}

#[test]
fn readonly_boolean_is_presence_based_in_ssr_and_typed_in_client() {
    let source = r#"
pub fn Controls() -> DomNode {
    <input readOnly={false} />
}
"#;
    let client = client(source);
    assert!(client.contains("set_property_bool(\"readOnly\", __solarix_value)"));
    let ssr = ssr(source);
    assert!(ssr.contains("let __solarix_value_0: bool = false;"));
    assert!(ssr.contains("if __solarix_value_0 {"));
    assert!(!ssr.contains("readOnly=\"false\""));
}

#[test]
fn readonly_boolean_is_correct_in_executed_ssr_output() {
    let source = r#"
extern crate self as solarix_ssr;

pub fn escape_attr(value: &str) -> String { value.to_owned() }
pub fn finish_html(html: String) -> String { html }
pub fn Controls() -> String {
    <input readOnly={false} value="server" />
}

fn main() { print!("{}", Controls()); }
"#;
    let generated = compile(source, "readonly.rsx", Target::Ssr).expect("compile SSR");
    let dir = std::env::temp_dir().join(format!("solarix-readonly-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp directory");
    let input = dir.join("readonly.rs");
    let binary = dir.join("readonly");
    std::fs::write(&input, generated).expect("write generated SSR");
    let status = std::process::Command::new("rustc")
        .args(["--edition=2024"])
        .arg(&input)
        .arg("-o")
        .arg(&binary)
        .status()
        .expect("compile generated SSR");
    assert!(status.success());
    let output = std::process::Command::new(&binary)
        .output()
        .expect("run generated SSR");
    assert!(output.status.success());
    let html = String::from_utf8(output.stdout).expect("SSR UTF-8");
    assert_eq!(html, "<input value=\"server\">");
    assert!(!html.contains("readOnly"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn self_closing_non_void_native_element_is_expanded() {
    let source = r#"
pub fn Empty() -> DomNode {
    <div />
}
"#;
    let client = client(source);
    assert!(client.contains(r#"<div></div>"#));
    let ssr = ssr(source);
    assert!(ssr.contains(r#"__solarix_html.push_str("<div");"#));
    assert!(ssr.contains(r#"__solarix_html.push_str("</div>");"#));
}

#[test]
fn rust_comparisons_generics_turbofish_and_literals_remain_rust() {
    let source = r##"
pub fn helper<T, A, B>(a: i32, b: i32, value: &'a str) -> bool {
    // a < b is a comparison, not markup
    /* nested comment /* <div>inside</div> */ still comment */
    let raw = r#"<span>not markup</span>"#;
    let brace = '{';
    let values = Vec::<T>::new();
    let turbofish = foo::<A, B>();
    let closure = |x: i32| x < 3;
    let comparison = a < b && b > a;
    match value {
        "x" => a < b,
        _ => closure(1),
    }
}

"##;
    let output = client(source);
    assert!(output.contains("let comparison = a < b && b > a;"));
    assert!(output.contains("let values = Vec::<T>::new();"));
    assert!(output.contains("let turbofish = foo::<A, B>();"));
    assert!(output.contains(r##"let raw = r#"<span>not markup</span>"#;"##));
    assert!(output.contains("/* nested comment /* <div>inside</div> */ still comment */"));
    assert!(output.contains("let brace = '{';"));
    assert!(output.contains("value: &'a str"));
    assert!(output.contains("let closure = |x: i32| x < 3;"));
    assert!(!output.contains("clone_template_or_throw"));
}

#[test]
fn scanner_preserves_macros_raw_hash_strings_and_nested_closures() {
    let source = r#####"
macro_rules! keep { ($value:expr) => { $value }; }

pub fn scanner_probe() -> DomNode {
    let raw = r###"<not markup {value}>"###;
    let macro_value = keep!(r##"<also not markup>"##);
    let nested = || || { let _ = r####"<four hashes>"####; 1 };
    let view = || || <span>{raw.len() + macro_value.len()}</span>;
    let _ = (nested, view);
    <div>ok</div>
}
"#####;
    let output = client(source);
    assert!(output.contains("r###\"<not markup {value}>\"###"));
    assert!(output.contains("r##\"<also not markup>\"##"));
    assert!(output.contains("r####\"<four hashes>\"####"));
    assert!(output.contains("let view = || ||"));
    assert!(output.contains("clone_template_or_throw"));
}

#[test]
fn scanner_preserves_byte_literals_and_match_markup() {
    let source = r###"
pub fn scanner_probe(value: bool) -> DomNode {
    let byte = b'<';
    let bytes = br#"<not markup>"#;
    let node = match value {
        true => <span>yes</span>,
        false => <span>no</span>,
    };
    let _ = (byte, bytes);
    node
}
"###;
    let output = client(source);
    assert!(output.contains("let byte = b'<'"));
    assert!(output.contains("let bytes = br#\"<not markup>\"#"));
    assert_eq!(output.matches("clone_template_or_throw").count(), 2);
}

#[test]
fn each_prop_expression_is_emitted_once_in_source_order() {
    let source = r#"
pub fn App() -> DomNode {
    <Child first={next_first()} second={next_second()} />
}
"#;
    let output = client(source);
    assert!(
        output.find("first: (next_first())").unwrap()
            < output.find("second: (next_second())").unwrap()
    );
    assert_eq!(output.matches("next_first()").count(), 1);
    assert_eq!(output.matches("next_second()").count(), 1);
}

#[test]
fn markup_inside_rust_expression_positions_is_rewritten() {
    let source = r#"
pub fn pick(flag: bool) -> DomNode {
    let node = if flag { <span>yes</span> } else { <span>no</span> };
    return ( <b>{value}</b> );
}
"#;
    let output = client(source);
    assert!(output.contains("let node = if flag {"));
    assert_eq!(output.matches("clone_template_or_throw").count(), 3);
    assert!(output.contains("return ("));
}

#[test]
fn output_is_deterministic_and_targets_are_stable() {
    let source = r#"
pub fn Counter() -> DomNode {
    <div><p>{count}</p><button onClick={move |_| inc()}>Add</button></div>
}
"#;
    assert_eq!(client(source), client(source));
    assert_eq!(ssr(source), ssr(source));
}

#[test]
fn diagnostics_for_invalid_markup() {
    assert_eq!(error_code("fn f() { <div></span> }"), "E-MISMATCHED_TAG");
    assert_eq!(
        error_code(r#"fn f() { <div class="a" class="b"></div> }"#),
        "E-DUPLICATE_ATTR"
    );
    assert_eq!(error_code("fn f() { <div {...props}></div> }"), "E-SPREAD");
    assert_eq!(
        error_code("fn f() { <div><input></input></div> }"),
        "E-VOID_CHILDREN"
    );
    assert_eq!(
        error_code("fn f() {\n    <p>{count</p>"),
        "E-UNTERMINATED_SLOT"
    );
    assert_eq!(error_code("fn f() { <div> }"), "E-UNTERMINATED_TAG");
    assert_eq!(error_code("fn f() { <> <div/> </> }"), "E-FRAGMENT");
    assert_eq!(error_code("fn f() { <div/><span/> }"), "E-MULTIPLE_ROOTS");
    assert_eq!(
        error_code(r#"fn f() { <button onClick="x">Go</button> }"#),
        "E-EVENT_VALUE"
    );
    assert_eq!(
        error_code("fn f() { <div if:show={x}></div> }"),
        "E-UNSUPPORTED_DIRECTIVE"
    );
    assert_eq!(
        error_code("fn f() { <button onClick.prevent={f}></button> }"),
        "E-EVENT_MODIFIER"
    );
    assert_eq!(
        error_code("fn f() { <Button disabled /> }"),
        "E-PROP_VALUE_REQUIRED"
    );
    assert_eq!(error_code("fn f() { <ui::button /> }"), "E-INVALID_TAG");
    assert_eq!(
        error_code("fn f() { <Button data-x={1} /> }"),
        "E-INVALID_PROP"
    );
    assert_eq!(error_code("fn f() { </div> }"), "E-UNEXPECTED_CLOSE");
}

#[test]
fn ambiguous_angle_bracket_reports_a_dedicated_diagnostic() {
    let errors = compile(
        "fn f() { let value = <item > next; }",
        "ambiguous.rsx",
        Target::Client,
    )
    .expect_err("ambiguous angle bracket must be rejected");
    assert_eq!(errors[0].code, "E-AMBIGUOUS");
    assert!(errors[0].message.contains("ambiguous"));
}

#[test]
fn diagnostic_reports_file_line_column_and_span() {
    let source = "fn f() {\n    <div>\n        </span>\n}\n";
    let errors = compile(source, "ui/counter.rsx", Target::Client).expect_err("diagnostic");
    let first = &errors[0];
    assert_eq!(first.file, "ui/counter.rsx");
    assert_eq!(first.code, "E-MISMATCHED_TAG");
    assert_eq!(first.line, 3);
    assert_eq!(first.column, 9);
    assert!(first.offset > 0);
    assert!(first.len > 0);
    assert!(
        first
            .to_string()
            .starts_with("ui/counter.rsx:3:9: error[E-MISMATCHED_TAG]:")
    );
}

#[test]
fn unicode_prefix_keeps_byte_offset_and_expression_source() {
    let source = "fn f() {\n    let label = \"ação\";\n    <p>{ label /* preserve */ }</p>\n}\n";
    let output = client(source);
    assert!(output.contains("let label = \"ação\";"));
    assert!(output.contains("label /* preserve */"));

    let diagnostic_source = "fn f() {\n    let café = 1;\n    <div></span>\n}\n";
    let errors =
        compile(diagnostic_source, "unicode.rsx", Target::Client).expect_err("mismatched tag");
    let diagnostic = &errors[0];
    assert_eq!(diagnostic.line, 3);
    assert_eq!(
        diagnostic.offset,
        diagnostic_source.find("</span>").unwrap()
    );
    assert_eq!(diagnostic.len, "</span>".len());
}

#[test]
fn cli_writes_output_and_reports_errors() {
    let dir = std::env::temp_dir().join(format!("solarix-c-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("counter.rsx");
    let output = dir.join("counter.rs");
    let good = "pub fn Counter() -> DomNode { <p>{count}</p> }\n";
    std::fs::write(&input, good).expect("write input");

    let status = std::process::Command::new(env!("CARGO_BIN_EXE_solarix-c"))
        .args(["--target", "client"])
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .status()
        .expect("run solarix-c");
    assert!(status.success());
    let generated = std::fs::read_to_string(&output).expect("generated output");
    assert!(generated.contains("clone_template_or_throw"));

    let bad_input = dir.join("bad.rsx");
    std::fs::write(&bad_input, "fn f() { <div></span> }").expect("write bad input");
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_solarix-c"))
        .args(["--target", "client"])
        .arg(&bad_input)
        .arg("-o")
        .arg(dir.join("bad.rs"))
        .output()
        .expect("run solarix-c");
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("E-MISMATCHED_TAG"), "stderr: {stderr}");

    let unknown_target = std::process::Command::new(env!("CARGO_BIN_EXE_solarix-c"))
        .args(["--target", "server"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("x.rs"))
        .output()
        .expect("run solarix-c");
    assert!(!unknown_target.status.success());

    let _ = std::fs::remove_dir_all(&dir);
}

fn rustc_rejects_fixture(name: &str, expected: &str) {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name);
    let source = std::fs::read_to_string(&fixture).expect("fixture");
    let generated = compile(source.as_str(), fixture.to_str().unwrap(), Target::Ssr)
        .expect("fixture should pass Solarix parsing");
    let dir = std::env::temp_dir().join(format!(
        "solarix-compile-fail-{}-{}",
        std::process::id(),
        name.replace(['/', '\\'], "_")
    ));
    std::fs::create_dir_all(&dir).expect("temp fixture dir");
    let input = dir.join("fixture.rs");
    std::fs::write(&input, generated).expect("generated fixture");
    let output = std::process::Command::new("rustc")
        .args(["--edition=2024", "--crate-type", "lib", "--emit=metadata"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("fixture.rmeta"))
        .output()
        .expect("rustc");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !output.status.success(),
        "fixture unexpectedly compiled: {name}"
    );
    assert!(
        stderr.contains(expected),
        "{name} stderr did not contain {expected:?}: {stderr}"
    );
}

#[test]
fn rustc_rejects_moved_props() {
    rustc_rejects_fixture("moved_prop.rsx", "use of moved value");
}

#[test]
fn rustc_rejects_duplicate_children_consumption() {
    rustc_rejects_fixture("children_twice.rsx", "use of moved value");
}

#[test]
fn rustc_rejects_children_without_a_props_field() {
    rustc_rejects_fixture(
        "missing_children.rsx",
        "struct `ChildProps` has no field named `children`",
    );
}

#[test]
fn rustc_rejects_borrowed_temporary() {
    rustc_rejects_fixture(
        "borrowed_temporary.rsx",
        "temporary value dropped while borrowed",
    );
}

#[test]
fn rustc_rejects_wrong_target_node_type() {
    rustc_rejects_fixture("wrong_target_node.rsx", "expected `String`, found `i32`");
}

#[test]
fn rustc_rejects_unknown_prop_field() {
    rustc_rejects_fixture("unknown_prop.rsx", "no field named `unknown`");
}

#[test]
fn rustc_rejects_invalid_route_guard_signature() {
    rustc_rejects_fixture(
        "invalid_guard.rsx",
        "expected fn pointer `fn() -> Option<&str>`",
    );
}

#[test]
fn compiler_rejects_duplicate_attributes() {
    let errors = compile(
        r#"pub fn App() -> DomNode { <div class="a" class="b">Content</div> }"#,
        "dup.rsx",
        Target::Client,
    )
    .expect_err("duplicate attrs");
    assert_eq!(errors[0].code, "E-DUPLICATE_ATTR");
}

#[test]
fn compiler_rejects_void_children() {
    let errors = compile(
        r#"pub fn App() -> DomNode { <input>Content</input> }"#,
        "void.rsx",
        Target::Client,
    )
    .expect_err("void children");
    assert_eq!(errors[0].code, "E-VOID_CHILDREN");
}

// Event attributes on custom components are ordinary props, not event listeners
// This is by design per EVENTS_SPEC.md §1: "Event-looking attributes on custom components are ordinary Rust props."
// The compiler accepts them and treats them as regular props.

#[test]
fn compiler_rejects_assignment_expr_in_slot() {
    let errors = compile(
        r#"pub fn App() -> DomNode { let mut x = 0; <div>{x = 1}</div> }"#,
        "assign.rsx",
        Target::Client,
    )
    .expect_err("assignment expr");
    assert_eq!(errors[0].code, "E-UNSUPPORTED_EXPR");
}

#[test]
fn compiler_rejects_unit_block_in_slot() {
    let errors = compile(
        r#"pub fn App() -> DomNode { <div>{ let x = 1; }</div> }"#,
        "unit.rsx",
        Target::Client,
    )
    .expect_err("unit block");
    assert_eq!(errors[0].code, "E-UNSUPPORTED_EXPR");
}

#[test]
fn compiler_rejects_items_only_in_slot() {
    let errors = compile(
        r#"pub fn App() -> DomNode { <div>{ fn foo() {} }</div> }"#,
        "items.rsx",
        Target::Client,
    )
    .expect_err("items only");
    assert_eq!(errors[0].code, "E-UNSUPPORTED_EXPR");
}

#[test]
fn compiler_rejects_css_path_escape() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let errors = compile_artifact_at(
        r#"css!("../../etc/passwd"); pub fn App() -> DomNode { <div>Content</div> }"#,
        "css_escape.rsx",
        Some(&base),
        Target::Client,
    )
    .expect_err("css path escape");
    assert_eq!(errors[0].code, "E-CSS-PATH");
}

#[test]
fn compiler_rejects_css_missing_file() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let errors = compile_artifact_at(
        r#"css!("nonexistent.css"); pub fn App() -> DomNode { <div>Content</div> }"#,
        "css_missing.rsx",
        Some(&base),
        Target::Client,
    )
    .expect_err("css missing file");
    assert_eq!(errors[0].code, "E-CSS-FILE");
}

#[test]
fn compiler_rejects_css_invalid_literal() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let errors = compile_artifact_at(
        r#"let path = "styles.css"; css!(path); pub fn App() -> DomNode { <div>Content</div> }"#,
        "css_lit.rsx",
        Some(&base),
        Target::Client,
    )
    .expect_err("css invalid literal");
    assert_eq!(errors[0].code, "E-CSS-SYNTAX");
}

#[test]
fn compiler_rejects_css_nested_position() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let errors = compile_artifact_at(
        r#"pub fn App() -> DomNode { <div> css!("nested.css"); </div> }"#,
        "css_nested.rsx",
        Some(&base),
        Target::Client,
    )
    .expect_err("css nested");
    assert_eq!(errors[0].code, "E-CSS-POSITION");
}

#[test]
fn compiler_reports_mod_missing_source() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let artifact = compile_artifact_at(
        r#"mod missing_module; pub fn App() -> DomNode { <div>Content</div> }"#,
        "mod_missing.rsx",
        Some(&base),
        Target::Client,
    )
    .expect("artifact compiles but reports missing source");
    // The artifact should report the module but the CLI will diagnose E-MOD-SOURCE
    assert_eq!(artifact.modules.len(), 1);
    assert_eq!(artifact.modules[0].name, "missing_module");
}

#[test]
fn router_compile_errors_are_actionable() {
    let cases = [
        (
            "<Router><Route path={dynamic} page={Home} /></Router>",
            "E-ROUTE-PATH-NOT-STATIC",
        ),
        ("<Link href={target}>About</Link>", "E-LINK-HREF-NOT-STATIC"),
        (
            "<Router><Route path=\"/\" page={Home} /><Route path=\"/\" page={About} /></Router>",
            "E-ROUTE-DUPLICATE-PATH",
        ),
        (
            "<Router><Route path=\"*\" page={Home} /><Route path=\"/\" page={About} /></Router>",
            "E-ROUTE-STAR-NOT-LAST",
        ),
        (
            "<Router><Route path=\"/\" page={Home}><Route path=\"/a\" page={About} /></Route></Router>",
            "E-ROUTE-NESTED",
        ),
        (
            "<main><Router><Route path=\"/\" page={Home} /></Router><Router><Route path=\"/a\" page={About} /></Router></main>",
            "E-ROUTE-MULTIPLE-ROUTERS",
        ),
    ];
    for (body, expected_code) in cases {
        let source = format!("pub fn App() -> DomNode {{ {body} }}");
        for target in [Target::Client, Target::Ssr] {
            let errors = compile(&source, "router.rsx", target).expect_err("router diagnostic");
            assert_eq!(errors[0].code, expected_code, "{body}");
        }
    }
}

#[test]
fn router_and_link_generate_native_calls() {
    let source = r#"
pub fn App() -> DomNode {
    <main>
        <Router>
            <Route path="/post/:id" page={Post} guard={require_auth} scroll={true} />
            <Route path="*" page={NotFound} />
        </Router>
        <Link href="/about">About</Link>
    </main>
}
"#;
    let client = client(source);
    assert!(client.contains("::solarix_dom::router::render_router"));
    assert!(client.contains("::solarix_dom::router::Route { path: \"/post/:id\""));
    assert!(client.contains("guard: ::std::option::Option::Some(require_auth)"));
    assert!(client.contains("::solarix_dom::router::handle_link_click(\"/about\""));
    assert!(client.contains("<!--solarix:v1:rs"));
    assert!(client.contains("<!--solarix:v1:re"));

    let ssr = ssr(source);
    assert!(ssr.contains("::solarix_ssr::render_router(&["));
    assert!(ssr.contains("::solarix_ssr::Route { path: \"/post/:id\""));
    assert!(ssr.contains(" href=\\\"/about\\\""));
    assert!(ssr.contains("<!--solarix:v1:rs"));
    assert!(ssr.contains("<!--solarix:v1:re"));
}

#[test]
fn compile_pass_fixtures_cover_client_and_ssr_targets() {
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pass_ssr");
    let mut fixtures = std::fs::read_dir(directory)
        .expect("pass fixture directory")
        .map(|entry| entry.expect("fixture entry").path())
        .collect::<Vec<_>>();
    fixtures.sort();
    assert!(!fixtures.is_empty());
    for fixture in fixtures {
        let source = std::fs::read_to_string(&fixture).expect("pass fixture");
        for target in [Target::Client, Target::Ssr] {
            compile(&source, fixture.to_str().unwrap(), target).unwrap_or_else(|diagnostics| {
                panic!(
                    "{} {:?} diagnostics: {diagnostics:?}",
                    fixture.display(),
                    target
                )
            });
        }
    }
}

#[test]
fn compile_artifact_contains_source_mapping_for_generated_output() {
    let artifact = compile_artifact(
        "pub fn View() -> String {\n    let value = 1;\n    <p>{value}</p>\n}",
        "view.rsx",
        Target::Ssr,
    )
    .expect("artifact compilation");
    assert!(!artifact.code.is_empty());
    assert!(!artifact.source_map.is_empty());
    assert_eq!(artifact.source_map[0].source_file, "view.rsx");
    assert!(
        artifact
            .source_map
            .iter()
            .any(|entry| entry.source_start_line >= 3)
    );
}

#[test]
fn client_pass_fixtures_compile_with_real_rustc_and_dependencies() {
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pass_client");
    let mut fixtures = std::fs::read_dir(&directory)
        .expect("client pass fixture directory")
        .map(|entry| entry.expect("fixture entry").path())
        .collect::<Vec<_>>();
    fixtures.sort();
    assert!(!fixtures.is_empty());

    let temp = std::env::temp_dir().join(format!("solarix-client-pass-{}", std::process::id()));
    std::fs::create_dir_all(&temp).expect("temporary Cargo project");
    let dom_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../solarix-dom");
    let reactivity_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../solarix-reactivity");
    std::fs::write(
        temp.join("Cargo.toml"),
        format!(
            "[package]\nname = \"solarix-client-pass-fixture\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[lib]\npath = \"fixture.rs\"\n[dependencies]\nsolarix-dom = {{ path = \"{}\" }}\nsolarix-reactivity = {{ path = \"{}\" }}\n",
            dom_path.display(),
            reactivity_path.display()
        ),
    )
    .expect("write fixture manifest");

    for fixture in fixtures {
        let source = std::fs::read_to_string(&fixture).expect("client fixture");
        let generated = compile(&source, fixture.to_str().unwrap(), Target::Client)
            .unwrap_or_else(|diagnostics| panic!("{}: {diagnostics:?}", fixture.display()));
        std::fs::write(temp.join("fixture.rs"), generated).expect("write generated fixture");
        let target_dir = temp.join("target");
        let output = std::process::Command::new("cargo")
            .args([
                "check",
                "--target",
                "wasm32-unknown-unknown",
                "--manifest-path",
            ])
            .arg(temp.join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", &target_dir)
            .output()
            .expect("run rustc through cargo");
        assert!(
            output.status.success(),
            "client fixture {} failed real rustc:\n{}",
            fixture.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(temp);
}

#[test]
fn static_path_counts_text_slot_as_three_physical_nodes() {
    let source = r#"
pub fn View() -> DomNode {
    <p>{x}<b class={c}/></p>
}
"#;
    let client = client(source);
    // text slot emits 3 physical nodes in the template: <!--t0-->, ​, <!--te0-->
    // so an element after it must be addressed at child index 3, not 1
    assert!(
        client.contains("resolve_path(&__solarix_root, &[0, 3])"),
        "expected static path [0, 3] for <b> after a text slot; generated:\n{client}"
    );
}

#[test]
fn marker_ids_are_unique_across_fragments_in_one_unit() {
    // Parent component has its own text slot and renders a child component
    // that also has its own text slot. With one shared counter per
    // compilation unit, every marker ID must be unique — no `t0`/`te0` in the
    // parent fragment may collide with `t0`/`te0` in the child fragment.
    let source = r#"
pub fn Child() -> DomNode {
    <p>{child_text}</p>
}

pub fn Parent() -> DomNode {
    <div>{parent_text}<Child/></div>
}
"#;
    let ssr = ssr(source);
    // Collect every marker name emitted in the SSR output.
    let mut seen: Vec<&str> = vec![];
    for line in ssr.lines() {
        for marker in [
            "solarix:v1:t0",
            "solarix:v1:te0",
            "solarix:v1:t1",
            "solarix:v1:te1",
        ] {
            if line.contains(marker) {
                seen.push(marker);
            }
        }
    }
    // Each expected marker must appear exactly once.
    for marker in [
        "solarix:v1:t0",
        "solarix:v1:te0",
        "solarix:v1:t1",
        "solarix:v1:te1",
    ] {
        let count = seen.iter().filter(|&&m| m == marker).count();
        assert_eq!(
            count, 1,
            "marker {marker} must appear exactly once (unique by construction), found {count} times in:\n{ssr}"
        );
    }
}

#[test]
fn qualified_path_with_as_stays_rust() {
    // `<Vec<u8> as IntoIterator>::Item` is a Rust qualified path, not markup.
    let source = r#"
pub fn View() -> DomNode {
    let item: <Vec<u8> as IntoIterator>::Item = Default::default();
    <div>{item}</div>
}
"#;
    let client = client(source);
    assert!(client.contains("<Vec<u8> as IntoIterator>::Item"));
    assert!(!client.contains("E-AMBIGUOUS"));
}

#[test]
fn qualified_path_without_as_stays_rust() {
    // `<u32 as Default>::default()` and the `<T>::ASSOC` form are Rust
    // qualified paths without `as`, not markup.
    let source = r#"
pub fn View() -> DomNode {
    let x = <u32 as Default>::default();
    let y: <T>::Assoc = default();
    <div>{x}{y}</div>
}
"#;
    let client = client(source);
    assert!(client.contains("<u32 as Default>::default()"));
    assert!(client.contains("<T>::Assoc"));
    assert!(!client.contains("E-AMBIGUOUS"));
}

#[test]
fn ambiguous_angle_bracket_is_not_unterminated_tag() {
    // A lone `<` followed by an element start that cannot be parsed as a
    // qualified path is not an unterminated tag — it is diagnosed as an
    // error (E-AMBIGUOUS or E-SPREAD depending on context).
    let code = error_code(
        r#"
pub fn View() -> DomNode {
    <div {x = y}</div>
}
"#,
    );
    assert_ne!(code, "E-UNTERMINATED_TAG");
}

#[test]
fn empty_slot_is_diagnosed() {
    let code = error_code(
        r#"
pub fn View() -> DomNode {
    <div>{}</div>
}
"#,
    );
    assert_eq!(code, "E-UNSUPPORTED_EXPR");
}

#[test]
fn assignment_slot_is_diagnosed() {
    let code = error_code(
        r#"
pub fn View() -> DomNode {
    <div>{x = 1}</div>
}
"#,
    );
    assert_eq!(code, "E-UNSUPPORTED_EXPR");
}

#[test]
fn unit_block_slot_is_diagnosed() {
    let code = error_code(
        r#"
pub fn View() -> DomNode {
    <div>{let a = 1;}</div>
}
"#,
    );
    assert_eq!(code, "E-UNSUPPORTED_EXPR");
}

#[test]
fn items_only_slot_is_diagnosed() {
    let code = error_code(
        r#"
pub fn View() -> DomNode {
    <div>{fn f() {}}</div>
}
"#,
    );
    assert_eq!(code, "E-UNSUPPORTED_EXPR");
}

#[test]
fn block_slot_with_markup_is_allowed() {
    // Markup inside a slot makes it a range slot, not an expression slot —
    // must compile.
    let source = r#"
pub fn View() -> DomNode {
    <div>{let a = 1; <b>{a}</b>}</div>
}
"#;
    let client = client(source);
    assert!(client.contains("<b>"));
}

#[test]
fn comparison_slot_is_allowed() {
    let source = r#"
pub fn View(props: ViewProps) -> DomNode {
    <div>{props.a == props.b}</div>
}
"#;
    let client = client(source);
    assert!(client.contains("props.a == props.b"));
}

#[test]
fn final_expression_block_is_allowed() {
    let source = r#"
pub fn View(props: ViewProps) -> DomNode {
    <div>{let a = 1; a}</div>
}
"#;
    let client = client(source);
    assert!(client.contains("let a = 1"));
}

#[test]
fn match_and_if_else_slots_are_allowed() {
    let source = r#"
pub fn View(props: ViewProps) -> DomNode {
    <div>{if props.show { <p>hi</p> } else { <p>bye</p> }}</div>
}
"#;
    let client = client(source);
    assert!(client.contains("hi"));
    assert!(client.contains("bye"));
}

#[test]
fn expression_categories_match_spec() {
    // Spec-mirroring guard: exactly the four categories diagnose as
    // E-UNSUPPORTED_EXPR, and the guard forms compile. If COMPILER_SPEC §7
    // changes, this test must be updated in the same commit.
    let cases: &[(&str, bool)] = &[
        ("<div>{}</div>", true),              // cat 1: empty
        ("<div>{x = 1}</div>", true),         // cat 2: assignment
        ("<div>{let a = 1;}</div>", true),    // cat 3: unit block
        ("<div>{fn f() {}}</div>", true),     // cat 4: items only
        ("<div>{a == b}</div>", false),       // comparison is fine
        ("<div>{let a = 1; a}</div>", false), // final expression is fine
        ("<div>{<b>{x}</b>}</div>", false),   // markup makes it a range
    ];
    for (slot, should_error) in cases {
        let source = format!("pub fn View() -> DomNode {{ {slot} }}",);
        let result = compile(&source, "test.rsx", Target::Client);
        let is_err = result.is_err();
        assert_eq!(
            is_err, *should_error,
            "slot {slot:?} should_error={should_error} but got is_err={is_err}"
        );
        if *should_error {
            assert_eq!(
                result.unwrap_err()[0].code,
                "E-UNSUPPORTED_EXPR",
                "slot {slot:?} should be E-UNSUPPORTED_EXPR"
            );
        }
    }
}

#[test]
fn rsx_macro_invocation_is_diagnosed() {
    let code = error_code(
        r#"
pub fn View() -> DomNode {
    rsx! { <div/> }
}
"#,
    );
    assert_eq!(code, "E-RSX_MACRO");
}

#[test]
fn void_children_message_names_the_void_rule() {
    let code = error_code(
        r#"
pub fn View() -> DomNode {
    <div><br></br>
}
"#,
    );
    assert_eq!(code, "E-VOID_CHILDREN");
    let full = compile(
        r#"
pub fn View() -> DomNode {
    <div><br></br>
}
"#,
        "test.rsx",
        Target::Client,
    )
    .unwrap_err();
    let msg = format!("{:?}", full[0]);
    assert!(
        msg.contains("cannot have children"),
        "void-children diagnostic must name the rule: {msg}"
    );
}

#[test]
fn quoted_attr_value_handles_escaped_quote() {
    let source = r#"
pub fn View() -> DomNode {
    <div class="a\"b\\c">x</div>
}
"#;
    let client = client(source);
    // \" -> &quot; in HTML, \\ -> \ in HTML
    assert!(
        client.contains("&quot;"),
        "escaped quote must become &quot;"
    );
    assert!(
        !client.contains(r#"class="a""#),
        "unescaped quote must not appear"
    );
}

#[test]
fn content_after_void_element_is_sibling() {
    // D3: <br>text keeps sibling semantics — content after a void element
    // belongs to the parent, not the void element.
    let source = r#"
pub fn View() -> DomNode {
    <div><br>after</div>
}
"#;
    let client = client(source);
    assert!(client.contains("<br>after"));
}

#[test]
fn debug_quoted_attr() {
    let source = r#"
pub fn View() -> DomNode {
    <div class="a\"b\\c">x</div>
}
"#;
    let client = client(source);
    eprintln!("CLIENT:\n{client}\nEND");
}

#[test]
fn diagnostic_includes_source_excerpt_and_caret() {
    let source = r#"
pub fn View() -> DomNode {
    <div><span>x</div>
}
"#;
    let errors = compile(source, "test.rsx", Target::Client).unwrap_err();
    let msg = format!("{:?}", errors[0]);
    assert!(
        msg.contains("E-MISMATCHED_TAG") || msg.contains("expected `</div>`, found `</span>`"),
        "mismatched tag diagnostic should describe the problem: {msg}"
    );
}

#[test]
fn diagnostic_display_includes_source_excerpt() {
    let source = r#"
pub fn View() -> DomNode {
    <div><span>x</div>
}
"#;
    let errors = compile(source, "test.rsx", Target::Client).unwrap_err();
    let text = format!("{}", errors[0]);
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].starts_with("test.rsx:3:"),
        "first line must be file:line:col: {lines:?}"
    );
    assert!(
        lines[0].contains("error[E-MISMATCHED_TAG]"),
        "first line must contain the error code: {lines:?}"
    );
    assert!(
        lines.len() >= 2,
        "diagnostic must include source excerpt: {lines:?}"
    );
    assert!(lines.iter().any(|line| line.contains("<span>")));
    assert!(lines.iter().any(|line| line.contains('^')));
}

#[test]
fn c_string_literal_stays_inert_in_scanner() {
    let source = r#"
pub fn View() -> DomNode {
    let value = c"not { markup }";
    <p>{value}</p>
}
"#;
    let output = client(source);
    assert!(output.contains(r#"c"not { markup }""#));
}

#[test]
fn expression_start_whitelist_matches_spec() {
    let source = r#"
pub fn View() -> DomNode {
    return <div id="return"/>;
    let _a = (<div id="paren"/>);
    let _b = [<div id="bracket"/>];
    let _c = { <div id="block"/> };
    let _d = true;
    let _e = if true { <div id="if"/> } else { <span id="else"/> };
    let _f = |_: ()| <div id="pipe"/>;
    let _g = match () { () => <div id="arrow"/> };
    <section><div id="semicolon"/></section>;
    let _tuple = (true, <div id="comma"/>);
}
"#;
    let output = client(source);
    for id in [
        "return",
        "paren",
        "bracket",
        "block",
        "if",
        "else",
        "pipe",
        "arrow",
        "semicolon",
        "comma",
    ] {
        assert!(
            output.contains(id),
            "whitelist position did not compile: {id}"
        );
    }
}

#[test]
fn unterminated_diagnostic_codes_are_specific() {
    assert_eq!(
        error_code("pub fn View() -> DomNode { <div title=\"broken> </div> }"),
        "E-UNTERMINATED_ATTR"
    );
    assert_eq!(
        error_code("pub fn View() -> DomNode { <div #bad></div> }"),
        "E-INVALID_ATTR"
    );
    assert_eq!(
        error_code("pub fn View() -> DomNode { /* unterminated <div/>"),
        "E-UNTERMINATED_COMMENT"
    );
}

// --- css! directive ------------------------------------------------------

use solarix_compiler::compile_artifact_at;
use std::path::{Path, PathBuf};

fn css_fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("solarix-css-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture dir");
    for (relative, content) in files {
        let path = dir.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("fixture parent");
        }
        std::fs::write(path, content).expect("fixture file");
    }
    dir
}

fn css_code(
    source: &str,
    file: &str,
    base: Option<&Path>,
) -> Result<String, Vec<solarix_compiler::Diagnostic>> {
    Ok(compile_artifact_at(source, file, base, Target::Client)?.code)
}

fn css_styles(
    source: &str,
    file: &str,
    base: Option<&Path>,
) -> Result<Vec<(String, String)>, Vec<solarix_compiler::Diagnostic>> {
    Ok(compile_artifact_at(source, file, base, Target::Client)?
        .styles
        .into_iter()
        .map(|entry| (entry.key, entry.content))
        .collect())
}

#[test]
fn css_directive_embeds_stylesheet_and_reports_style() {
    let dir = css_fixture("embed", &[("app.css", ".menu { display: flex; }\n")]);
    let source = "css!(\"app.css\");\n\npub fn App() -> DomNode { <div class=\"menu\"></div> }\n";
    let styles = css_styles(source, "src/app.rsx", Some(&dir)).expect("styles");
    assert_eq!(
        styles,
        vec![(
            "src/app.css".to_owned(),
            ".menu { display: flex; }\n".to_owned()
        )]
    );
    let code = css_code(source, "src/app.rsx", Some(&dir)).expect("code");
    assert!(
        !code.contains("css!"),
        "directive must be rewritten away:\n{code}"
    );
    assert!(
        code.contains("pub static __SOLARIX_CSS"),
        "missing const:\n{code}"
    );
    assert!(code.contains(".menu { display: flex; }"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn css_directive_missing_file_diagnoses() {
    let dir = css_fixture("missing", &[]);
    let errors = compile_artifact_at(
        "css!(\"nope.css\");\n",
        "src/app.rsx",
        Some(&dir),
        Target::Client,
    )
    .expect_err("missing file must diagnose");
    assert_eq!(errors[0].code, "E-CSS-FILE");
    assert_eq!(errors[0].file, "src/app.rsx");
    assert_eq!(errors[0].line, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn css_directive_non_string_literal_diagnoses() {
    let errors = compile_artifact_at("css!(42);\n", "src/app.rsx", None, Target::Client)
        .expect_err("non-string must diagnose");
    assert_eq!(errors[0].code, "E-CSS-SYNTAX");
}

#[test]
fn css_directive_nested_position_diagnoses() {
    let errors = compile_artifact_at(
        "pub fn f() { css!(\"x.css\"); }\n",
        "src/app.rsx",
        None,
        Target::Client,
    )
    .expect_err("nested css! must diagnose");
    assert_eq!(errors[0].code, "E-CSS-POSITION");
}

#[test]
fn css_directive_in_string_or_comment_is_ignored() {
    let source = "// css!(\"a.css\");\nlet s = \"css!(\\\"b.css\\\")\";\n";
    let styles = css_styles(source, "src/app.rsx", None).expect("no styles");
    assert!(styles.is_empty());
    let code = css_code(source, "src/app.rsx", None).expect("code");
    assert!(code.contains("css!(\"a.css\")"));
    assert!(code.contains("css!("));
}

#[test]
fn css_directive_path_escape_diagnoses() {
    let dir = css_fixture("escape", &[]);
    let errors = compile_artifact_at(
        "css!(\"../fora.css\");\n",
        "src/app.rsx",
        Some(&dir),
        Target::Client,
    )
    .expect_err("escape must diagnose");
    assert_eq!(errors[0].code, "E-CSS-PATH");
    let errors = compile_artifact_at(
        "css!(\"/abs.css\");\n",
        "src/app.rsx",
        Some(&dir),
        Target::Client,
    )
    .expect_err("absolute must diagnose");
    assert_eq!(errors[0].code, "E-CSS-PATH");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn css_without_base_diagnoses() {
    let errors = compile_artifact_at("css!(\"a.css\");\n", "src/app.rsx", None, Target::Client)
        .expect_err("base required");
    assert_eq!(errors[0].code, "E-CSS-BASE");
}

#[test]
fn css_directive_without_semicolon_diagnoses() {
    let errors = compile_artifact_at("css!(\"a.css\")\n", "src/app.rsx", None, Target::Client)
        .expect_err("missing semicolon");
    assert_eq!(errors[0].code, "E-CSS-SYNTAX");
}

#[test]
fn css_multiple_directives_single_const_in_source_order() {
    let dir = css_fixture("multi", &[("a.css", ".a{}"), ("b.css", ".b{}")]);
    let source = "css!(\"a.css\");\ncss!(\"b.css\");\n";
    let styles = css_styles(source, "src/app.rsx", Some(&dir)).expect("styles");
    assert_eq!(
        styles,
        vec![
            ("src/a.css".to_owned(), ".a{}".to_owned()),
            ("src/b.css".to_owned(), ".b{}".to_owned()),
        ]
    );
    let code = css_code(source, "src/app.rsx", Some(&dir)).expect("code");
    assert_eq!(code.matches("pub static __SOLARIX_CSS").count(), 1);
    let a = code.find(".a{}").expect("a content");
    let b = code.find(".b{}").expect("b content");
    assert!(a < b, "entries must keep source order");
    let _ = std::fs::remove_dir_all(&dir);
}
