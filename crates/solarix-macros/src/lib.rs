//! Solarix `rsx!` procedural macro.
//!
//! Parses JSX-like markup tokens and emits ordinary Rust for the Solarix DOM
//! (client, `wasm32`) and SSR (native) targets. The macro is not a Rust
//! parser: Rust expressions inside `{ ... }` slots are preserved as tokens and
//! left to `rustc` for type checking.

extern crate proc_macro;

use proc_macro::TokenStream;
use proc_macro2::{Delimiter, Span, TokenStream as TokenStream2, TokenTree};
use quote::{quote, quote_spanned};

mod codegen;
mod lex;
mod parser;
mod props;
mod slot_counter;
#[cfg(test)]
mod tests;

/// Marks a JSX-like component template.
#[proc_macro]
pub fn rsx(input: TokenStream) -> TokenStream {
    let input = TokenStream2::from(input);
    let (source, spans) = reconstruct_source(input);

    let client = match codegen::compile_markup(&source, "rsx", codegen::Target::Client) {
        Ok(code) => code,
        Err(diagnostics) => {
            return error_tokens(&diagnostics, &spans).into();
        }
    };
    let ssr = match codegen::compile_markup(&source, "rsx", codegen::Target::Ssr) {
        Ok(code) => code,
        Err(diagnostics) => {
            return error_tokens(&diagnostics, &spans).into();
        }
    };

    let client_tokens: TokenStream2 = match client.parse() {
        Ok(tokens) => tokens,
        Err(error) => {
            let span = spans.first().map_or_else(Span::call_site, |s| s.span);
            let message = format!("rsx! internal client codegen error: {error}");
            return quote_spanned! { span => compile_error!(#message) }.into();
        }
    };
    let ssr_tokens: TokenStream2 = match ssr.parse() {
        Ok(tokens) => tokens,
        Err(error) => {
            let span = spans.first().map_or_else(Span::call_site, |s| s.span);
            let message = format!("rsx! internal SSR codegen error: {error}");
            return quote_spanned! { span => compile_error!(#message) }.into();
        }
    };

    quote! {
        {
            #[cfg(target_arch = "wasm32")]
            #client_tokens
            #[cfg(not(target_arch = "wasm32"))]
            #ssr_tokens
        }
    }
    .into()
}

struct MappedSpan {
    start: usize,
    end: usize,
    span: Span,
}

fn error_tokens(diagnostics: &[codegen::Diagnostic], spans: &[MappedSpan]) -> TokenStream2 {
    let mut tokens = TokenStream2::new();
    for diagnostic in diagnostics {
        let span = span_for_offset(spans, diagnostic.offset);
        let message = format!("{}: {}", diagnostic.code, diagnostic.message);
        tokens.extend(quote_spanned! { span => compile_error!(#message); });
    }
    tokens
}

fn span_for_offset(spans: &[MappedSpan], offset: usize) -> Span {
    spans
        .iter()
        .find(|mapped| offset >= mapped.start && offset < mapped.end)
        .or_else(|| spans.last())
        .map_or_else(Span::call_site, |mapped| mapped.span)
}

/// Reconstructs a Rust/markup source string from a token stream. Whitespace is
/// not present in proc-macro token trees, so a conservative spacing heuristic
/// inserts spaces only where two word-like tokens would otherwise merge.
fn reconstruct_source(tokens: TokenStream2) -> (String, Vec<MappedSpan>) {
    let mut source = String::new();
    let mut spans = Vec::new();
    append_tokens(&mut source, &mut spans, tokens);
    (source, spans)
}

fn append_tokens(source: &mut String, spans: &mut Vec<MappedSpan>, tokens: TokenStream2) {
    for token in tokens {
        match token {
            TokenTree::Ident(ident) => {
                append_text(source, spans, &ident.to_string(), ident.span());
            }
            TokenTree::Literal(literal) => {
                append_text(source, spans, &literal.to_string(), literal.span());
            }
            TokenTree::Punct(punct) => {
                append_text(source, spans, &punct.as_char().to_string(), punct.span());
            }
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                append_text(source, spans, open, group.span_open());
                append_tokens(source, spans, group.stream());
                append_text(source, spans, close, group.span_close());
            }
        }
    }
}

fn append_text(source: &mut String, spans: &mut Vec<MappedSpan>, text: &str, span: Span) {
    if text.is_empty() {
        return;
    }
    if let (Some(previous), Some(next)) = (source.chars().last(), text.chars().next())
        && needs_space(previous, next)
    {
        source.push(' ');
    }
    let start = source.len();
    source.push_str(text);
    spans.push(MappedSpan {
        start,
        end: source.len(),
        span,
    });
}

fn needs_space(previous: char, next: char) -> bool {
    let word_end =
        previous.is_alphanumeric() || matches!(previous, '_' | '"' | '\'' | '}' | ')' | ']' | ',');
    let word_start = next.is_alphanumeric() || matches!(next, '_' | '"' | '\'' | '{');
    word_end && word_start
}
