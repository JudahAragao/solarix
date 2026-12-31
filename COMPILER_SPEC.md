# Compiler Specification

## 1. Responsibility

`solarix-compiler` recognizes the constrained markup grammar embedded in Rust expression positions and emits ordinary Rust. It is not a full Rust parser or type checker. Rust expressions should be preserved verbatim; `rustc` validates their syntax, types, visibility, and ownership.

## 2. Parsing model

Use three scanner modes:

1. **Rust mode:** preserve ordinary Rust source while tracking lexical state and delimiter nesting.
2. **Markup mode:** parse tag names, attributes, children, closing tags, and self-closing syntax.
3. **Rust-expression mode:** after `{`, scan to its matching `}` and preserve the exact source slice.

The compiler MUST NOT interpret every `<` as markup.

## 3. Rust/markup boundary

Markup is entered only at a documented expression-start position. For v0.1.0, use a conservative whitelist of expression positions rather than attempting to support every possible Rust grammar location.

The normative whitelist is: immediately after the keywords `return`, `else`, or
`if`; and immediately after `{`, `(`, `[`, `;`, `,`, `=`, `=>`, or `|` (ignoring
whitespace and comments). The implementation must keep this list synchronized
with the scanner; markup outside it remains Rust or receives an ambiguity
diagnostic.

A `<` begins markup only if:
- the scanner is in an allowed expression-start position;
- the following tokens match a valid Solarix tag start;
- the complete opening element can be structurally parsed;
- the context is not a Rust comparison, generic argument, turbofish, or continuation of another expression.

Examples such as `a < b`, `Vec::<T>::new()`, generic bounds, and `foo::<A, B>()` remain Rust. The scanner diagnoses only structural ambiguities it can identify, such as an incomplete qualified path or a `<` that has neither a valid markup opening nor a complete Rust path/comparison. If neither interpretation can be proven, emit `E-AMBIGUOUS` instead of guessing; parentheses may be recommended.

## 4. Rust-aware balanced scanner

The scanner MUST handle nested `{}`, `()`, `[]`; normal/raw/byte strings; escaped quotes; char and byte-char literals; lifetimes; line comments; nested block comments; closures; macro token groups; `if/else`; `match`; and generic syntax containing `>`.

Delimiters inside strings/comments are inert. Preserve byte offsets and source spans. Regex-only brace matching is prohibited.

## 5. Grammar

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
```

Native tags are lowercase HTML names. Custom components start uppercase; qualified paths such as `ui::Button` are supported. Opening and closing names must match. Void elements cannot have children. Spread syntax is unsupported.

Native attributes and custom props have separate validation paths. Duplicate attributes/props are errors. Event attributes apply only to native elements; event-looking component attributes are ordinary Rust props.

## 6. AST and source locations

Build a small source-located AST with element, component, text, and expression nodes. Every node/attribute has a span. Expression nodes retain their exact original source slice and byte range. The AST does not infer Rust expression types.

## 7. Code generation

- Slot IDs are sequential, deterministic, and assigned in depth-first source order per component template.
- Client and SSR use the same traversal and slot-ID algorithm across the whole compilation unit, so the same markup template produces identical marker IDs for both targets.
- Shared `.rsx` functions should keep one markup body and select the target-aware return type (for example a `#[cfg]`-gated `DomNode` type alias). Duplicating markup in separate client/SSR functions changes the slot sequence and breaks marker parity.
- Generated code uses fully qualified Solarix paths, not injected wildcard imports.
- Custom tags generate ordinary Rust function calls plus typed props struct literals; this is generated output, not public syntax.
- Identical source/options/compiler version produce deterministic output.

Diagnostics include file, line, column, span, error code, and actionable message. Diagnose malformed/mismatched tags, duplicate attributes, invalid props, unsupported spreads, void-element children, unterminated slots, ambiguous `<`, and unsupported expression result categories.

Unsupported expression result categories are diagnosed syntactically (code `E-UNSUPPORTED_EXPR`) with a message naming the category. The four categories are exhaustive for v0.1.0:

1. **Empty slot** — `{}` (only whitespace or nothing between the braces).
2. **Top-level assignment expression** — `{ x = y }`, where `=` is at nesting level 0 and is not part of `==`, `=>`, `>=`, `<=`, `!=`, and is not part of a `let`/`mut` declaration. Comparison operators are explicitly excluded.
3. **Unit-producing block** — the block's last statement ends in `;` with no final expression (`{ let a = 1; }`, `{ foo(); }`).
4. **Items-only block** — the top level consists solely of item declarations with no final expression (`{ fn f() {} }`, `{ struct S; }`, `{ use x; }`).

Type-level result categories (for example, type mismatches, trait bounds) are left to `rustc` per §1. Anything syntactically ambiguous is passed to `rustc` without diagnosis — there are no false positives.

## 8. Required tests

Comparison vs markup; generics/turbofish; nested closures; raw strings with hashes; char vs lifetime; nested comments; macros; `if`/`match`; qualified components; mismatched tags; void elements; duplicate props; deterministic client/SSR IDs; compile-pass and compile-fail fixtures.

The v0.2.0 compiler gate additionally verifies that generated Rust source maps
preserve the originating `.rsx` file and span for compiler diagnostics and
remap machine-readable `rustc` diagnostics when the generated location has a
mapping.

Full Rust parsing, macro expansion, arbitrary markup positions, fragments, spreads, and automatic ambiguity recovery are deferred.

## 9. v0.2.0 development integration

The compiler remains a deterministic `.rsx` to `.rs` transformation. The
development server may invoke the compiler library or the `solarix-c` binary,
but both paths MUST produce the same output for the same source, target,
compiler version, and options.

The development build MUST compile the same source generation for both
`Target::Client` and `Target::Ssr`. Compiler diagnostics are forwarded to the
development diagnostic protocol with their original file, span, code, and
message. A compiler failure MUST stop publication of that build generation.

For development diagnostics, the compiler MUST also be able to produce a
versioned source-map artifact. Entries use one-based line/column positions,
half-open generated intervals, and the original `.rsx` file plus source span.
The existing string-returning compile API remains available; the artifact API
is `compile_artifact`. Rust diagnostics are remapped through this map when a
generated interval has an entry. An unmapped diagnostic retains its generated
Rust location and is labeled as generated-code output. Byte offsets are used
internally and Unicode columns are reported as scalar-value columns.

The watcher and development server are not parser extensions. Development
mode MUST NOT broaden markup entry positions, accept unsupported syntax, or
turn compiler errors into browser runtime fallbacks.

## 10. v0.2.0 module and CSS directives

At top level of a `.rsx` file, the compiler recognizes two item-level
pre-passes before normal `.rsx` compilation:

- `css!("relative/path.css");` reads the stylesheet relative to the `.rsx`
  file directory, embeds it in the generated Rust, and records a `StyleEntry`
  in `CompileArtifact.styles` keyed by the project-relative path with `/`
  separators. Duplicate keys keep the first occurrence. Invalid syntax, nested
  position, missing files, and path escapes fail with `E-CSS-*` diagnostics
  carrying file, line, column, and span. The `solarix-c` single-file output
  embeds `pub static __SOLARIX_CSS` entries; the development pipeline injects
  styles from `SOLARIX_STYLES` instead.
- Top-level `mod name;` declarations are preserved as Rust and reported in
  source order in `CompileArtifact.modules`; the CLI resolves them to
  `<dir>/name.rsx` or `<dir>/name/mod.rsx` transitively in depth-first source
  order and reports `E-MOD-SOURCE` when no `.rsx` source exists.

CSS and module discovery are not parser extensions: markup entry positions,
AST rules, slot IDs, and generated Rust determinism are unchanged. The compiler
rejects a second `<Router>` in the same template root with
`E-ROUTE-MULTIPLE-ROUTERS`. An artifact carries both the generated code and
the source map entries used by the development pipeline.
