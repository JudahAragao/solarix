use super::*;
use quote::quote;

fn expand(input: TokenStream2) -> (String, String) {
    let (source, _spans) = reconstruct_source(input);
    let client =
        codegen::compile_markup(&source, "rsx", codegen::Target::Client).expect("client codegen");
    let ssr = codegen::compile_markup(&source, "rsx", codegen::Target::Ssr).expect("ssr codegen");
    (client, ssr)
}

#[test]
fn rsx_expands_to_dom_node() {
    let (client, _ssr) = expand(quote! { <div>Hello</div> });
    assert!(client.contains("::solarix_dom::clone_template_or_throw"));
    assert!(client.contains("::solarix_dom::attach_owner"));
}

#[test]
fn emits_text_slot_with_marker() {
    let (client, ssr) = expand(quote! {
        <p>{name.get()}</p>
    });
    assert!(client.contains("solarix:v1:t0"));
    assert!(client.contains("solarix:v1:te0"));
    assert!(client.contains("::solarix_dom::effect"));
    assert!(ssr.contains("<!--solarix:v1:t0-->"));
    assert!(ssr.contains("escape_text"));
}

#[test]
fn determinism_client_and_ssr_marker_sequences_match() {
    fn markers(code: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut rest = code;
        while let Some(index) = rest.find("solarix:v1:") {
            let tail = &rest[index..];
            let end = tail
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == ':'))
                .unwrap_or(tail.len());
            let marker = tail[..end].to_owned();
            if out.last() != Some(&marker) && !out.contains(&marker) {
                out.push(marker);
            }
            rest = &tail[end..];
        }
        out
    }

    let (client, ssr) = expand(quote! {
        <main>
            <h1>Title</h1>
            <p>{count.get()}</p>
            <button onClick={move |_| set_count.set(1)}>Add</button>
            <Widget value={count.get()} />
        </main>
    });
    assert_eq!(markers(&client), markers(&ssr));
}

#[test]
fn invalid_markup_produces_diagnostic_with_span() {
    let (source, spans) = reconstruct_source(quote! { <div>Hello });
    let errors = codegen::compile_markup(&source, "rsx", codegen::Target::Client)
        .expect_err("unclosed tag must fail");
    assert!(!errors.is_empty());
    let span = span_for_offset(&spans, errors[0].offset);
    let tokens = error_tokens(&errors, &spans);
    let _ = (span, tokens.to_string());
}

#[test]
fn duplicate_attribute_is_rejected() {
    let input: TokenStream2 = quote! { <div class="a" class="b"></div> };
    let (source, _) = reconstruct_source(input);
    let errors = codegen::compile_markup(&source, "rsx", codegen::Target::Client)
        .expect_err("duplicate attr must fail");
    assert!(errors[0].code == "E-DUPLICATE_ATTR");
}

#[test]
fn mismatched_closing_tag_is_rejected() {
    let (source, _) = reconstruct_source(quote! { <div>Hello</span> });
    assert!(codegen::compile_markup(&source, "rsx", codegen::Target::Client).is_err());
}

#[test]
fn empty_slot_is_rejected() {
    let (source, _) = reconstruct_source(quote! { <div>{}</div> });
    let errors = codegen::compile_markup(&source, "rsx", codegen::Target::Client)
        .expect_err("empty slot must fail");
    assert!(errors[0].code == "E-UNSUPPORTED_EXPR");
}

#[test]
fn void_element_with_children_is_rejected() {
    let (source, _) = reconstruct_source(quote! { <input>{x}</input> });
    let errors = codegen::compile_markup(&source, "rsx", codegen::Target::Client)
        .expect_err("void children must fail");
    assert!(errors[0].code == "E-VOID_CHILDREN");
}

#[test]
fn router_and_link_are_supported() {
    let (client, ssr) = expand(quote! {
        <Router>
            <Route path="/" page={Home} />
            <Route path="/about" page={About} />
        </Router>
    });
    assert!(client.contains("render_router"));
    assert!(ssr.contains("render_router"));
}

#[test]
fn spread_attribute_on_element_emits_spread_props_call() {
    let input: TokenStream2 = quote! { <div {...props}></div> };
    let (source, _) = reconstruct_source(input);
    let client = codegen::compile_markup(&source, "rsx", codegen::Target::Client)
        .expect("spread should lower to runtime call");
    assert!(client.contains("::solarix::spread_props"));
}

#[test]
fn context_provider_uses_owner_scope_on_client_and_provider_guard_on_ssr() {
    let input: TokenStream2 = quote! {
        <theme.Provider value={theme.get()}>
            <Child />
        </theme.Provider>
    };
    let (source, _) = reconstruct_source(input);
    let client = codegen::compile_markup(&source, "rsx", codegen::Target::Client)
        .expect("provider should lower on client");
    let ssr = codegen::compile_markup(&source, "rsx", codegen::Target::Ssr)
        .expect("provider should lower on ssr");
    assert!(
        client.contains("::solarix_dom::install_context"),
        "{client}"
    );
    assert!(client.contains(".id()"), "{client}");
    assert!(ssr.contains("Context::provide"), "{ssr}");
    assert!(ssr.contains("theme"), "{ssr}");
}

#[test]
fn context_provider_requires_value_prop() {
    let (source, _) = reconstruct_source(quote! { <theme.Provider><Child /></theme.Provider> });
    let errors = codegen::compile_markup(&source, "rsx", codegen::Target::Client)
        .expect_err("provider without value must fail");
    assert!(errors[0].code == "E-PROVIDER-VALUE", "{errors:?}");
}

#[test]
fn context_provider_rejects_extra_props() {
    let (source, _) =
        reconstruct_source(quote! { <theme.Provider value={1} extra={2}></theme.Provider> });
    let errors = codegen::compile_markup(&source, "rsx", codegen::Target::Client)
        .expect_err("provider with extra prop must fail");
    assert!(errors[0].code == "E-PROVIDER-ATTR", "{errors:?}");
}

#[test]
fn static_text_keeps_spaces_between_tokens() {
    let (client, _ssr) = expand(quote! { <p>Hello {name} world</p> });
    assert!(client.contains("Hello "), "{client}");
    assert!(client.contains(" world"), "{client}");
    let (_, ssr) = expand(quote! { <p>one two</p> });
    assert!(ssr.contains("one two"), "{ssr}");
}

#[test]
fn provider_lowering_uses_context_provider_props() {
    let (client, ssr) = expand(quote! {
        <div>
            <theme.Provider value={"light"}>
                <Child />
            </theme.Provider>
        </div>
    });
    assert!(client.contains("ContextProviderProps"), "{client}");
    assert!(ssr.contains("ContextProviderProps"), "{ssr}");
    assert!(client.contains("install_context"), "{client}");
    assert!(ssr.contains("Context::provide"), "{ssr}");
    println!("CLIENT:\n{client}\nSSR:\n{ssr}");
}
