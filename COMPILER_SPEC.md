# Compiler Specification (v0.4.0 — `rsx!` proc macro)

## 1. Responsibility

In v0.4.0 the public markup entry point is the `rsx!` procedural macro in
`solarix-macros`. It parses JSX-like markup tokens and emits ordinary Rust
inline during `rustc` compilation. There is no separate markup compiler crate
or binary. `rustc` expands `rsx!` and reports diagnostics directly.

`rustc` remains the Rust compiler: it validates generated Rust syntax, types,
visibility, lifetimes, ownership, and borrowing. The macro is not a Rust parser
and does not type-check Rust expressions.

## 2. Input and parsing model

The macro receives a `TokenStream`. Token trees are reconstructed into a
markup source string with a conservative token-boundary spacing heuristic
(whitespace is not present in proc-macro token trees). Markup is parsed only at
documented expression-start positions:

- top level of `rsx! { ... }`;
- after the keywords `return`, `else`, `if`;
- after `{`, `(`, `[`, `;`, `,`, `=`, `=>`, `|`.

A nested `rsx! { ... }` invocation inside a slot expression is preserved
verbatim for `rustc` to expand after the outer macro, and counts as rendered
range output.

`<` starts markup only when the parser can structurally recognize an opening
tag. Comparisons, generics, and turbofish outside expression-start positions
remain Rust. Unresolvable structural ambiguities produce an explicit
`E-AMBIGUOUS` diagnostic instead of a guess.

## 3. Grammar

```text
Markup          := Element
Element         := NativeElement | ComponentElement
NativeElement   := "<" HtmlName Attributes "/>"
                 | "<" HtmlName Attributes ">" Children "</" HtmlName ">"
ComponentElement:= "<" ComponentPath Props "/>"
                 | "<" ComponentPath Props ">" Children "</" ComponentPath ">"
Children        := (Text | RustSlot | Element)*
RustSlot        := "{" RustExpression "}"
Attribute       := Name | Name "=" StringLiteral
                 | Name "=" "{" RustExpression "}"
                 | "{" "..." RustExpression "}"   // spread
```

Native tags are lowercase HTML names. Custom components start uppercase;
qualified paths such as `ui::Button` are supported. Opening and closing names
must match. Void elements cannot have children. Fragments (`<>...</>`) and
multiple roots remain unsupported.

Spread attributes (`{...props}`) are accepted only on native elements. The
macro emits a call to `::solarix::spread_props(&props, |name, value| ...)`; the
value type must implement `solarix::props::SpreadProps`. The macro never
expands unknown struct fields. Component prop spreading is rejected with
`E-SPREAD-COMPONENT`.

## 4. AST and diagnostics

The macro keeps a small source-located AST (element, component, text, slot).
Spans map reconstructed-source byte offsets back to the original
`proc_macro2::Span` of the offending token, so errors point to the `.rs` line
and column. Diagnostics include an error code and message and are emitted with
`compile_error!` at that span.

Diagnosed cases include: unclosed tags, mismatched closing tags, duplicate
attributes/props, void-element children, empty or unsupported expression slots
(`E-UNSUPPORTED_EXPR`), unterminated slots, unsupported directives
(`if:`/`for:`), event modifiers, router misuse, invalid paths, multiple roots,
and invalid spread syntax.

## 5. Code generation

- Code generation runs twice from the same reconstructed source: client
  (`Target::Client`) and SSR (`Target::Ssr`), using the shared traversal.
- Slot IDs are sequential, deterministic, and assigned depth-first per `rsx!`
  invocation (per component template). Client and SSR passes reset their
  counters per invocation and therefore emit the same marker IDs
  (`solarix:v1:tN`/`teN`/`rsN`/`reN`) for the same template.
- The emitted expression is a cfg-split block:
  - `#[cfg(target_arch = "wasm32")]` -> client DOM code producing `DomNode`;
  - `#[cfg(not(target_arch = "wasm32"))]` -> SSR code producing the component
    return type (`String` / `TrustedHtml` via `finish_html`).
- Generated code uses fully qualified paths (`::solarix_dom::...`,
  `::solarix_ssr::...`, `::solarix::...`), not injected wildcard imports.
- Components generate ordinary function calls with typed props struct
  literals. Children use `Children::deferred` on the client and
  `Children::from_trusted_html` on SSR.
- `<Router>`, `<Route>`, and `<Link>` are lowered to the existing router
  runtime calls; a second `<Router>` in one template root is
  `E-ROUTE-MULTIPLE-ROUTERS`.
- Identical source produces deterministic output.

## 6. v0.4.0 authoring and CLI generation

- Markup is authored inside `rsx! { ... }` in ordinary `.rs` source files.
  Authors use native Rust `mod` declarations, `include_str!`, and other normal
  Rust mechanisms for source and CSS assets.
- `cargo-solarix` mirrors `.rs` source files into `src/generated/{client,ssr}/`
  and discovers native `mod name;` declarations to mirror sibling modules.
  Diagnostics come from `rustc` against the authored `.rs` lines.
- Macro expansion happens inside `rustc`; there is no separate compiler binary
  or crate.

## 7. Required tests

- Macro unit tests: tokenizer/codegen shape, invalid markup diagnostics,
  duplicate attributes, void children, empty slots, router lowering, spread
  lowering.
- Determinism: identical client/SSR marker sequence for the same `rsx!` source.
- Compile-fail fixtures: unclosed tag, mismatched tag, duplicate attribute,
  empty slot, void element children, `{...props}` without `SpreadProps`.
- Examples and scaffold compile for both `wasm32-unknown-unknown` and native.


## v0.4.0 context provider lowering

- `<ctx.Provider value={expr}>children</ctx.Provider>` is recognized as a
  special component when the tag ends in `.Provider` and the prefix is a Rust
  path. The provider accepts exactly one `value` prop and optional children.
- Both targets construct the real `::solarix::ContextProviderProps<T>` with
  `value` and one-shot `children` fields, then destructure it.
- Client output creates a child `OwnerScope`, installs it, stores the value with
  `install_context`, consumes `children.into_fragment()`, and attaches
  ownership. Provider values are snapshots for that component instance; no
  implicit component re-execution occurs.
- SSR output builds deferred `Children`, wraps the rendered children in
  `Context::provide`, and writes the trusted HTML between the normal `rs`/`re`
  range markers.
- Diagnostics: `E-PROVIDER-VALUE` (missing or empty `value`),
  `E-PROVIDER-ATTR` (unknown or duplicate prop), `E-SPREAD-COMPONENT` (spread on
  a provider).
- Token reconstruction inserts a separating space before `{` and after a word
  so inline markup text such as `Hello {name} world` keeps its spaces.
- Spread values support `bool`, `i32`, `String`, and `&'static str`. Other
  runtime value types fail explicitly: client throws a JavaScript error from
  `spread_type_error`; SSR panics with an actionable message. They are never
  silently converted to empty attributes.
