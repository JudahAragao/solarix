//! Markup parser/codegen ported from the v0.2.0 `.rsx` compiler for the
//! `rsx!` procedural macro. Not a Rust parser: only markup at supported
//! expression-start positions is rewritten.

#![allow(dead_code)]

use std::collections::BTreeSet;
use std::fmt;

use crate::lex::{
    block_comment_end, escape_attr, escape_text, event_name, is_boolean_attribute,
    line_comment_end, literal_end, rust_string_literal,
};
use crate::parser::{Attr, AttrValue, Component, Element, Node, Parser, Span};

/// Compilation target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Browser DOM output (`wasm32`).
    Client,
    /// Native HTML string output.
    Ssr,
}

/// A generated-Rust span mapped back to the originating `.rsx` source.
/// Positions are one-based lines/columns and half-open columns are used for
/// both intervals. Entries for Rust expressions are exact generated spans;
/// generated scaffolding without a source expression is intentionally absent
/// and must remain labeled as generated code by development tooling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceMapEntry {
    pub generated_start_line: usize,
    pub generated_start_column: usize,
    pub generated_end_line: usize,
    pub generated_end_column: usize,
    pub source_file: String,
    pub source_start_line: usize,
    pub source_start_column: usize,
    pub source_end_line: usize,
    pub source_end_column: usize,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileArtifact {
    pub code: String,
    pub source_map: Vec<SourceMapEntry>,
    /// Top-level `mod name;` declarations found in the source (order of appearance).
    pub modules: Vec<ModuleDecl>,
    /// CSS stylesheets embedded via `css!("path.css")` directives (deduped by key, order of appearance).
    pub styles: Vec<StyleEntry>,
}

/// A top-level module declaration (`mod name;` or `pub mod name;`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleDecl {
    pub name: String,
    pub line: usize,
    pub column: usize,
}

/// A CSS stylesheet entry from a `css!` directive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleEntry {
    /// Project-relative key (forward slashes), used for deduplication and injection.
    pub key: String,
    /// Raw CSS content.
    pub content: String,
    /// Source line of the directive.
    pub line: usize,
    /// Source column of the directive.
    pub column: usize,
}

type SourceHint = (Span, String, &'static str);

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Client => f.write_str("client"),
            Self::Ssr => f.write_str("ssr"),
        }
    }
}

impl std::str::FromStr for Target {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "client" => Ok(Self::Client),
            "ssr" => Ok(Self::Ssr),
            other => Err(format!(
                "unknown target `{other}`; expected `client` or `ssr`"
            )),
        }
    }
}

/// Actionable compiler diagnostic with file, line, column, span, and code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub offset: usize,
    pub len: usize,
    pub code: &'static str,
    pub message: String,
    /// The source line on which the diagnostic occurred, used to render an
    /// excerpt with a caret under the offending span.
    pub source_line: Option<String>,
}

impl Diagnostic {
    pub(crate) fn at(
        file: &str,
        source: &str,
        span: Span,
        code: &'static str,
        message: impl Into<String>,
    ) -> Self {
        let offset = span.start.min(source.len());
        let end = span.end.min(source.len()).max(offset);
        let mut line = 1usize;
        let mut line_start = 0usize;
        for (index, ch) in source.char_indices() {
            if index >= offset {
                break;
            }
            if ch == '\n' {
                line += 1;
                line_start = index + 1;
            }
        }
        let column = source[line_start..offset].chars().count() + 1;
        // Extract the full source line containing the offset, for excerpt display.
        let mut line_end = source.len();
        for (index, ch) in source[line_start..].char_indices() {
            if ch == '\n' {
                line_end = line_start + index;
                break;
            }
        }
        let source_line = source[line_start..line_end].to_owned();
        Self {
            file: file.to_owned(),
            line,
            column,
            offset,
            len: end - offset,
            code,
            message: message.into(),
            source_line: Some(source_line),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{}:{}:{}: error[{}]: {}",
            self.file, self.line, self.column, self.code, self.message
        )?;
        if let Some(line) = &self.source_line {
            writeln!(f, "    {line}")?;
            let caret_col = self.column.saturating_sub(1);
            let caret_len = self.len.max(1);
            let caret = " ".repeat(caret_col) + &"^".repeat(caret_len);
            writeln!(f, "    {caret}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostic {}

#[derive(Default)]
pub(crate) struct DiagnosticSink {
    pub(crate) items: Vec<Diagnostic>,
}

impl DiagnosticSink {
    pub(crate) fn push(&mut self, diagnostic: Diagnostic) {
        self.items.push(diagnostic);
    }
}

/// Compiles `.rsx` source into ordinary Rust source for `target`.
///
/// On failure the generated output is discarded and every diagnostic is
/// returned. Successful output is deterministic for the same source, file
/// name, and target.
pub fn compile(source: &str, file: &str, target: Target) -> Result<String, Vec<Diagnostic>> {
    compile_with_hints(source, file, target).map(|(output, _)| output)
}

/// Compiles top-level `rsx!` markup into ordinary Rust source for `target`.
pub fn compile_markup(source: &str, file: &str, target: Target) -> Result<String, Vec<Diagnostic>> {
    compile_with_hints(source, file, target).map(|(output, _)| output)
}

fn compile_with_hints(
    source: &str,
    file: &str,
    target: Target,
) -> Result<(String, Vec<SourceHint>), Vec<Diagnostic>> {
    let mut compiler = Compiler {
        source,
        file,
        target,
        diagnostics: DiagnosticSink::default(),
        failed: false,
        next_slot: 0,
        source_hints: Vec::new(),
    };
    let output = compiler.rewrite_range(0, source.len(), true).0;
    if compiler.diagnostics.items.is_empty() && !compiler.failed {
        Ok((output, compiler.source_hints))
    } else {
        Err(compiler.diagnostics.items)
    }
}

struct Compiler<'a> {
    source: &'a str,
    file: &'a str,
    target: Target,
    diagnostics: DiagnosticSink,
    failed: bool,
    // One slot counter per compilation unit, threaded through every fragment
    // builder so marker IDs are unique across nested fragments/components by
    // construction (deterministic depth-first order).
    next_slot: usize,
    source_hints: Vec<SourceHint>,
}

#[derive(Default)]
struct ClientBuilder {
    html: String,
    resolutions: Vec<String>,
    actions: Vec<String>,
    next_element: usize,
}

#[derive(Default)]
struct SsrBuilder {
    statements: Vec<String>,
    next_temp: usize,
}

#[derive(Clone, Copy)]
enum SlotKind {
    Text,
    Range,
    Children,
}

/// Physical nodes a slot pushes into the static template HTML. Static child
/// paths are physical offsets, so every `child_index` advance must match this.
fn slot_node_count(kind: SlotKind) -> usize {
    match kind {
        // <!--tN--> + dedicated text node + <!--teN-->
        SlotKind::Text => 3,
        // <!--rsN--> + <!--reN--> (adjacent in the static template)
        SlotKind::Range | SlotKind::Children => 2,
    }
}

/// Shared depth-first AST traversal used by both target emitters. Target
/// builders provide the output-specific hooks, while this function keeps the
/// visitation order identical for client and SSR code generation.
fn walk_nodes(nodes: &[Node], mut visit: impl FnMut(&Node)) {
    for node in nodes {
        visit(node);
    }
}

impl Compiler<'_> {
    fn error(&mut self, span: Span, code: &'static str, message: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::at(self.file, self.source, span, code, message));
    }

    /// Rewrites a Rust source range, replacing markup at allowed
    /// expression-start positions. Returns the output and the number of
    /// top-level markup elements replaced.
    fn rewrite_range(
        &mut self,
        start: usize,
        end: usize,
        initial_expect_expr: bool,
    ) -> (String, usize) {
        let source = self.source;
        let bytes = source.as_bytes();
        let end = end.min(bytes.len());
        let mut out = String::new();
        let mut i = start;
        let mut expect_expr = initial_expect_expr;
        let mut markup_count = 0usize;

        while i < end {
            if self.failed {
                break;
            }
            let byte = bytes[i];
            if byte.is_ascii_whitespace() {
                out.push(byte as char);
                i += 1;
                continue;
            }
            if byte == b'/' && i + 1 < end && bytes[i + 1] == b'/' {
                let comment_end = line_comment_end(source, i).min(end);
                out.push_str(&source[i..comment_end]);
                i = comment_end;
                continue;
            }
            if byte == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
                match block_comment_end(source, i) {
                    Some(comment_end) => {
                        let comment_end = comment_end.min(end);
                        out.push_str(&source[i..comment_end]);
                        i = comment_end;
                        continue;
                    }
                    None => {
                        self.error(
                            Span {
                                start: i,
                                end: end.min(i + 2),
                            },
                            "E-UNTERMINATED_COMMENT",
                            "unterminated block comment",
                        );
                        self.failed = true;
                        break;
                    }
                }
            }
            if let Some(literal_end) = literal_end(source, i) {
                let literal_end = literal_end.min(end);
                out.push_str(&source[i..literal_end]);
                i = literal_end;
                expect_expr = false;
                continue;
            }

            let ch = source[i..].chars().next().unwrap();
            if ch.is_alphabetic() || ch == '_' {
                let ident_start = i;
                i += ch.len_utf8();
                while i < end {
                    let next = source[i..].chars().next().unwrap();
                    if next.is_alphanumeric() || next == '_' {
                        i += next.len_utf8();
                    } else {
                        break;
                    }
                }
                let ident = &source[ident_start..i];
                // A nested `rsx!` macro invocation inside a slot expression is
                // left verbatim for `rustc` to expand after this macro. It
                // produces rendered output, so it counts as markup/range output.
                if ident == "rsx" {
                    let mut j = i;
                    while j < end && source[j..].chars().next().is_some_and(char::is_whitespace) {
                        j += 1;
                    }
                    if j < end && source[j..].starts_with('!') {
                        let mut k = j + 1;
                        while k < end && source[k..].chars().next().is_some_and(char::is_whitespace)
                        {
                            k += 1;
                        }
                        if k < end
                            && source[k..].starts_with('{')
                            && let Some(close) = crate::lex::find_matching_brace(source, k, end)
                        {
                            out.push_str(&source[ident_start..close + 1]);
                            i = close + 1;
                            markup_count += 1;
                            expect_expr = false;
                            continue;
                        }
                    }
                }
                out.push_str(ident);
                expect_expr = matches!(ident, "return" | "else" | "if");
                continue;
            }
            if ch.is_ascii_digit() {
                let number_start = i;
                i += ch.len_utf8();
                while i < end {
                    let next = source[i..].chars().next().unwrap();
                    if next.is_ascii_alphanumeric() || next == '_' {
                        i += next.len_utf8();
                    } else {
                        break;
                    }
                }
                out.push_str(&source[number_start..i]);
                expect_expr = false;
                continue;
            }

            if byte == b'<' && expect_expr {
                let next = source[i + 1..end].chars().next();
                match next {
                    Some(c) if c.is_ascii_alphabetic() => {
                        if looks_like_qualified_path(source, i, end) {
                            out.push('<');
                            i += 1;
                            expect_expr = false;
                            continue;
                        }
                        if looks_like_ambiguous_angle(source, i, end) {
                            self.error(
                                Span {
                                    start: i,
                                    end: (i + 1).min(end),
                                },
                                "E-AMBIGUOUS",
                                "`<` is ambiguous here between Solarix markup and a Rust expression; add parentheses or complete the element",
                            );
                            self.failed = true;
                            break;
                        }
                        let parsed =
                            Parser::new(source, self.file, &mut self.diagnostics).parse_element(i);
                        match parsed {
                            Ok(node) => {
                                markup_count += 1;
                                let generated = self.emit_markup(&node);
                                if self.failed {
                                    break;
                                }
                                self.source_hints
                                    .push((node.span(), generated.clone(), "markup"));
                                out.push_str(&generated);
                                i = node.span().end;
                                expect_expr = false;
                                let next_pos = self.skip_trivia(i, end);
                                if next_pos < end
                                    && bytes[next_pos] == b'<'
                                    && source[next_pos + 1..end]
                                        .chars()
                                        .next()
                                        .is_some_and(|c| c.is_ascii_alphabetic())
                                {
                                    self.error(
                                        Span { start: next_pos, end: next_pos + 1 },
                                        "E-MULTIPLE_ROOTS",
                                        "multiple root elements are not supported; wrap them in one root element",
                                    );
                                    self.failed = true;
                                    break;
                                }
                            }
                            Err(()) => {
                                self.failed = true;
                                break;
                            }
                        }
                        continue;
                    }
                    Some('>') => {
                        self.error(
                            Span { start: i, end: (i + 2).min(end) },
                            "E-FRAGMENT",
                            "fragments (`<>...</>`) are not supported in v0.1.0; use one root element",
                        );
                        self.failed = true;
                        break;
                    }
                    Some('/') => {
                        self.error(
                            Span {
                                start: i,
                                end: (i + 2).min(end),
                            },
                            "E-UNEXPECTED_CLOSE",
                            "unexpected closing tag without an opening element",
                        );
                        self.failed = true;
                        break;
                    }
                    _ => {
                        out.push('<');
                        i += 1;
                        expect_expr = false;
                        continue;
                    }
                }
            }

            match byte {
                b'{' | b'(' | b'[' => {
                    out.push(byte as char);
                    i += 1;
                    expect_expr = true;
                }
                b'}' | b')' | b']' => {
                    out.push(byte as char);
                    i += 1;
                    expect_expr = false;
                }
                b';' | b',' => {
                    out.push(byte as char);
                    i += 1;
                    expect_expr = true;
                }
                b'=' => {
                    if i + 1 < end && bytes[i + 1] == b'>' {
                        out.push_str("=>");
                        i += 2;
                        expect_expr = true;
                    } else if i + 1 < end && bytes[i + 1] == b'=' {
                        out.push_str("==");
                        i += 2;
                        expect_expr = false;
                    } else {
                        let prev = i.checked_sub(1).map(|p| bytes[p]);
                        let compound = prev.is_some_and(|p| {
                            matches!(
                                p,
                                b'=' | b'!'
                                    | b'<'
                                    | b'>'
                                    | b'+'
                                    | b'-'
                                    | b'*'
                                    | b'/'
                                    | b'%'
                                    | b'&'
                                    | b'|'
                                    | b'^'
                            )
                        });
                        out.push('=');
                        i += 1;
                        expect_expr = !compound;
                    }
                }
                b'|' => {
                    if i + 1 < end && bytes[i + 1] == b'|' {
                        out.push_str("||");
                        i += 2;
                        expect_expr = false;
                    } else {
                        out.push('|');
                        i += 1;
                        expect_expr = true;
                    }
                }
                b'-' => {
                    if i + 1 < end && bytes[i + 1] == b'>' {
                        out.push_str("->");
                        i += 2;
                    } else {
                        out.push('-');
                        i += 1;
                    }
                    expect_expr = false;
                }
                _ => {
                    out.push(ch);
                    i += ch.len_utf8();
                    expect_expr = false;
                }
            }
        }
        (out, markup_count)
    }

    fn skip_trivia(&self, mut i: usize, end: usize) -> usize {
        let bytes = self.source.as_bytes();
        loop {
            while i < end && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                i = line_comment_end(self.source, i).min(end);
                continue;
            }
            if i + 1 < end
                && bytes[i] == b'/'
                && bytes[i + 1] == b'*'
                && let Some(comment_end) = block_comment_end(self.source, i)
            {
                i = comment_end.min(end);
                continue;
            }
            return i;
        }
    }

    /// Rewrites a `{...}` expression slot and returns the generated Rust and
    /// whether any markup was found inside it.
    fn rewrite_slot(&mut self, span: Span) -> Option<(String, usize)> {
        // Diagnose unsupported expression result categories (F1, D1) —
        // syntactic only, anything ambiguous is left to rustc.
        let inner = &self.source[span.start..span.end];
        if let Some(category) = unsupported_slot_category(inner) {
            self.error(
                span,
                "E-UNSUPPORTED_EXPR",
                format!("unsupported expression result category: {category}"),
            );
            return None;
        }
        let (code, markup_count) = self.rewrite_range(span.start, span.end, true);
        if self.failed {
            None
        } else {
            self.source_hints
                .push((span, code.clone(), "rust-expression"));
            Some((code, markup_count))
        }
    }

    // -----------------------------------------------------------------
    // Router and link validation/extraction
    // -----------------------------------------------------------------

    fn extract_router_routes(&mut self, component: &Component) -> Option<Vec<RouteSpec>> {
        if let Some(attr) = component.attrs.first() {
            self.error(
                attr.span,
                "E-ROUTE-INVALID-ATTR",
                format!("`<Router>` does not accept attribute `{}`", attr.name),
            );
            self.failed = true;
            return None;
        }
        let mut routes = Vec::new();
        let mut seen_paths = BTreeSet::new();
        for child in &component.children {
            let Node::Component(route) = child else {
                self.error(
                    child.span(),
                    "E-ROUTE-INVALID-CHILD",
                    "`<Router>` children must be `<Route>` declarations",
                );
                self.failed = true;
                return None;
            };
            if !is_route_component(route) {
                self.error(
                    child.span(),
                    "E-ROUTE-INVALID-CHILD",
                    format!("`<{}>` is not a `<Route>` declaration", route.path),
                );
                self.failed = true;
                return None;
            }
            if !route.children.is_empty() {
                self.error(
                    route.span,
                    "E-ROUTE-NESTED",
                    "nested `<Route>` children are not supported; declare composed paths at one level",
                );
                self.failed = true;
                return None;
            }
            let spec = self.extract_route(route)?;
            if !seen_paths.insert(spec.path.clone()) {
                self.error(
                    spec.path_span,
                    "E-ROUTE-DUPLICATE-PATH",
                    format!("duplicate route path `{}`", spec.path),
                );
                self.failed = true;
                return None;
            }
            routes.push(spec);
        }
        for (index, route) in routes.iter().enumerate() {
            if route.path == "*" && index + 1 < routes.len() {
                self.error(
                    route.route_span,
                    "E-ROUTE-STAR-NOT-LAST",
                    "the `*` fallback route must be the last `<Route>` child",
                );
                self.failed = true;
                return None;
            }
        }
        Some(routes)
    }

    fn extract_route(&mut self, route: &Component) -> Option<RouteSpec> {
        let mut path_attr: Option<&Attr> = None;
        let mut page_attr: Option<&Attr> = None;
        let mut scroll_expr = "false".to_owned();
        let mut guard_expr: Option<String> = None;
        for attr in &route.attrs {
            match attr.name.as_str() {
                "path" => path_attr = Some(attr),
                "page" => page_attr = Some(attr),
                "scroll" => match &attr.value {
                    AttrValue::Static { value } if value == "true" || value == "false" => {
                        scroll_expr = value.clone();
                    }
                    AttrValue::Dynamic { expr_span } => {
                        let (rewritten, markup_count) = self.rewrite_slot(*expr_span)?;
                        if markup_count > 0 {
                            self.error(
                                *expr_span,
                                "E-ROUTE-SCROLL-INVALID",
                                "`scroll` must be a boolean expression",
                            );
                            self.failed = true;
                            return None;
                        }
                        scroll_expr = rewritten.trim().to_owned();
                    }
                    _ => {
                        self.error(
                            attr.span,
                            "E-ROUTE-SCROLL-INVALID",
                            "`scroll` must be `true` or `false`",
                        );
                        self.failed = true;
                        return None;
                    }
                },
                "guard" => match &attr.value {
                    AttrValue::Dynamic { expr_span } => {
                        let (rewritten, markup_count) = self.rewrite_slot(*expr_span)?;
                        if markup_count > 0 {
                            self.error(
                                *expr_span,
                                "E-ROUTE-GUARD-INVALID",
                                "`guard` must be a function path, not markup",
                            );
                            self.failed = true;
                            return None;
                        }
                        guard_expr = Some(rewritten.trim().to_owned());
                    }
                    _ => {
                        self.error(
                            attr.span,
                            "E-ROUTE-GUARD-INVALID",
                            "`guard` must be a function path such as `guard={require_auth}`",
                        );
                        self.failed = true;
                        return None;
                    }
                },
                other => {
                    self.error(
                        attr.span,
                        "E-ROUTE-INVALID-ATTR",
                        format!("`<Route>` does not accept attribute `{other}`"),
                    );
                    self.failed = true;
                    return None;
                }
            }
        }
        let Some(path_attr) = path_attr else {
            self.error(
                route.span,
                "E-ROUTE-PATH-NOT-STATIC",
                "`<Route>` requires a static string `path` attribute",
            );
            self.failed = true;
            return None;
        };
        let AttrValue::Static { value: path } = &path_attr.value else {
            self.error(
                path_attr.span,
                "E-ROUTE-PATH-NOT-STATIC",
                "`path` must be a static string literal such as `path=\"/about\"`",
            );
            self.failed = true;
            return None;
        };
        if path.is_empty()
            || (path != "*" && !path.starts_with('/'))
            || path.contains('?')
            || path.contains('#')
        {
            self.error(
                path_attr.span,
                "E-ROUTE-PATH-INVALID",
                format!("invalid route path `{path}`; use `/path`, `/path/:param`, or `*`"),
            );
            self.failed = true;
            return None;
        }
        let Some(page_attr) = page_attr else {
            self.error(
                route.span,
                "E-ROUTE-PAGE-MISSING",
                "`<Route>` requires a `page={Component}` prop",
            );
            self.failed = true;
            return None;
        };
        let AttrValue::Dynamic { expr_span } = &page_attr.value else {
            self.error(
                page_attr.span,
                "E-ROUTE-PAGE-INVALID",
                "`page` must be a component or function path such as `page={Home}`",
            );
            self.failed = true;
            return None;
        };
        let (rewritten, markup_count) = self.rewrite_slot(*expr_span)?;
        if markup_count > 0 {
            self.error(
                *expr_span,
                "E-ROUTE-PAGE-INVALID",
                "`page` must be a component or function path, not markup",
            );
            self.failed = true;
            return None;
        }
        Some(RouteSpec {
            path: path.clone(),
            page: rewritten.trim().to_owned(),
            scroll: scroll_expr,
            guard: guard_expr,
            path_span: path_attr.span,
            route_span: route.span,
        })
    }

    fn extract_link_href(&mut self, component: &Component) -> Option<String> {
        let mut href: Option<String> = None;
        for attr in &component.attrs {
            if attr.name != "href" {
                self.error(
                    attr.span,
                    "E-LINK-INVALID-ATTR",
                    format!("`<Link>` does not accept attribute `{}`", attr.name),
                );
                self.failed = true;
                return None;
            }
            match &attr.value {
                AttrValue::Static { value } => href = Some(value.clone()),
                _ => {
                    self.error(
                        attr.span,
                        "E-LINK-HREF-NOT-STATIC",
                        "`href` must be a static string literal such as `href=\"/about\"`",
                    );
                    self.failed = true;
                    return None;
                }
            }
        }
        match href {
            Some(href) => Some(href),
            None => {
                self.error(
                    component.span,
                    "E-LINK-HREF-NOT-STATIC",
                    "`<Link>` requires a static string `href` attribute",
                );
                self.failed = true;
                None
            }
        }
    }

    // -----------------------------------------------------------------
    // Client code generation
    // -----------------------------------------------------------------

    fn client_fragment(&mut self, nodes: &[Node]) -> String {
        let mut builder = ClientBuilder::default();
        self.client_emit_nodes(&mut builder, nodes, &[], 0);
        if self.failed {
            return String::new();
        }
        let mut code = String::new();
        code.push_str("{\n");
        code.push_str("    let __solarix_scope = ::solarix_dom::ensure_owner_scope();\n");
        code.push_str("    let __solarix_scope_guard = __solarix_scope.install();\n");
        code.push_str(&format!(
            "    const __SOLARIX_TEMPLATE: &str = {};\n",
            rust_string_literal(&builder.html)
        ));
        code.push_str(
            "    let __solarix_root = ::solarix_dom::clone_template_or_throw(__SOLARIX_TEMPLATE);\n",
        );
        for resolution in &builder.resolutions {
            push_indented(&mut code, resolution, 1);
        }
        for action in &builder.actions {
            push_indented(&mut code, action, 1);
        }
        code.push_str("    drop(__solarix_scope_guard);\n");
        code.push_str("    ::solarix_dom::attach_owner(__solarix_root, __solarix_scope)\n}");
        code
    }

    fn client_emit_nodes(
        &mut self,
        builder: &mut ClientBuilder,
        nodes: &[Node],
        parent_path: &[usize],
        mut child_index: usize,
    ) {
        walk_nodes(nodes, |node| {
            if self.failed {
                return;
            }
            match node {
                Node::Text { text, .. } => {
                    if !text.is_empty() {
                        builder.html.push_str(&escape_text(text));
                        child_index += 1;
                    }
                }
                Node::Slot { expr_span, .. } => {
                    let Some((rewritten, markup_count)) = self.rewrite_slot(*expr_span) else {
                        return;
                    };
                    let trimmed = self.source[expr_span.start..expr_span.end].trim();
                    let kind = if markup_count > 0 {
                        SlotKind::Range
                    } else if is_children_expr(trimmed) {
                        SlotKind::Children
                    } else {
                        SlotKind::Text
                    };
                    let id = self.next_slot;
                    self.next_slot += 1;
                    match kind {
                        SlotKind::Text => {
                            let marker = format!("solarix:v1:t{id}");
                            let end_marker = format!("solarix:v1:te{id}");
                            builder.html.push_str(&format!("<!--{marker}-->"));
                            builder.html.push('\u{200B}');
                            builder.html.push_str(&format!("<!--{end_marker}-->"));
                            child_index += slot_node_count(kind);
                            builder.resolutions.push(format!(
                                "let __solarix_marker_{id} = ::solarix_dom::find_marker(&__solarix_root, \"{marker}\").unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
                            ));
                            builder.actions.push(format!(
                                "let __solarix_text_{id} = ::solarix_dom::create_text_after(&__solarix_marker_{id}).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
                            ));
                            builder.actions.push(format!(
                            "::solarix_dom::effect({{\n    let __solarix_target = __solarix_text_{id}.clone();\n    move || {{\n        let __solarix_value = {rewritten};\n        __solarix_target\n            .set_text_content(&::std::format!(\"{{}}\", __solarix_value))\n            .unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));\n    }}\n}}).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
                            ));
                        }
                        SlotKind::Range | SlotKind::Children => {
                            let start_marker = format!("solarix:v1:rs{id}");
                            let end_marker = format!("solarix:v1:re{id}");
                            builder
                                .html
                                .push_str(&format!("<!--{start_marker}--><!--{end_marker}-->"));
                            child_index += slot_node_count(kind);
                            builder.resolutions.push(format!(
                                "let __solarix_rs_{id} = ::solarix_dom::find_marker(&__solarix_root, \"{start_marker}\").unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
                            ));
                            builder.resolutions.push(format!(
                                "let __solarix_re_{id} = ::solarix_dom::find_marker(&__solarix_root, \"{end_marker}\").unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
                            ));
                            if matches!(kind, SlotKind::Range) {
                                // Every range item runs in its own child scope
                                // (DYNAMIC_RANGES §5). Old item scopes are
                                // disposed when the range is replaced.
                                builder.actions.push(format!(
                                    "::solarix_dom::handle_result(::solarix_dom::range_effect(&__solarix_rs_{id}, &__solarix_re_{id}, move || {{\n            let __solarix_scope = ::solarix_dom::child_scope().unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));\n            let __solarix_scope_guard = __solarix_scope.install();\n            let __solarix_result = {rewritten};\n            drop(__solarix_scope_guard);\n            __solarix_result\n        }}));"
                                ));
                            } else {
                                builder.actions.push(format!(
                                    "::solarix_dom::handle_result(::solarix_dom::insert_children(&__solarix_rs_{id}, &__solarix_re_{id}, {rewritten}));"
                                ));
                            }
                        }
                    }
                }
                Node::Element(element) => {
                    let node_index = child_index;
                    child_index += 1;
                    let mut path = parent_path.to_vec();
                    path.push(node_index);
                    self.client_emit_element(builder, element, &path);
                }
                Node::Component(component) => {
                    if is_link_component(component) {
                        let node_index = child_index;
                        child_index += 1;
                        let mut path = parent_path.to_vec();
                        path.push(node_index);
                        self.client_emit_link(builder, component, &path);
                    } else {
                        let node_index = child_index;
                        child_index += 2;
                        let _ = node_index;
                        self.client_emit_component(builder, component);
                    }
                }
            }
        });
    }

    fn client_element_handle(
        &mut self,
        builder: &mut ClientBuilder,
        handle: &mut Option<String>,
        path: &[usize],
    ) -> String {
        if let Some(existing) = handle {
            return existing.clone();
        }
        let var = format!("__solarix_el_{}", builder.next_element);
        builder.next_element += 1;
        builder.resolutions.push(format!(
            "let {var} = ::solarix_dom::resolve_path(&__solarix_root, &{}).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));",
            path_literal(path)
        ));
        *handle = Some(var.clone());
        var
    }

    fn client_emit_element(
        &mut self,
        builder: &mut ClientBuilder,
        element: &Element,
        path: &[usize],
    ) {
        builder.html.push('<');
        builder.html.push_str(&element.name);
        let mut handle: Option<String> = None;

        for attr in &element.attrs {
            if self.failed {
                return;
            }
            if let Some(event) = event_name(&attr.name) {
                let slot_id = self.next_slot;
                self.next_slot += 1;
                let _ = slot_id;
                let AttrValue::Dynamic { expr_span, .. } = &attr.value else {
                    continue;
                };
                let Some((rewritten, _)) = self.rewrite_slot(*expr_span) else {
                    return;
                };
                let el = self.client_element_handle(builder, &mut handle, path);
                builder.actions.push(format!(
                    "::solarix_dom::listen(&{el}, \"{event}\", {rewritten}).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
                ));
                continue;
            }
            match &attr.value {
                AttrValue::Empty => {
                    builder.html.push(' ');
                    builder.html.push_str(&attr.name);
                }
                AttrValue::Static { value } => {
                    builder.html.push(' ');
                    builder.html.push_str(&attr.name);
                    builder.html.push_str("=\"");
                    builder.html.push_str(&escape_attr(value));
                    builder.html.push('"');
                }
                AttrValue::Spread { expr_span } => {
                    let Some((rewritten, _)) = self.rewrite_slot(*expr_span) else {
                        return;
                    };
                    let el = self.client_element_handle(builder, &mut handle, path);
                    builder.actions.push(format!(
                        "::solarix::spread_props(&({rewritten}), |__solarix_name, __solarix_value| {{\n    let __solarix_element = {el}.clone();\n    let __solarix_text = if let Some(__v) = __solarix_value.downcast_ref::<bool>() {{\n        if *__v {{ ::std::string::String::from(\"true\") }} else {{ ::std::string::String::from(\"false\") }}\n    }} else if let Some(__v) = __solarix_value.downcast_ref::<i32>() {{\n        ::std::format!(\"{{}}\", __v)\n    }} else if let Some(__v) = __solarix_value.downcast_ref::<String>() {{\n        __v.clone()\n    }} else if let Some(__v) = __solarix_value.downcast_ref::<&'static str>() {{\n        ::std::string::String::from(*__v)\n    }} else {{\n        ::solarix_dom::throw(::solarix_dom::spread_type_error(__solarix_name))\n    }};\n    __solarix_element.set_attribute(__solarix_name, &__solarix_text).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));\n}});"
                    ));
                }
                AttrValue::Dynamic { expr_span, .. } => {
                    let slot_id = self.next_slot;
                    self.next_slot += 1;
                    let Some((rewritten, _)) = self.rewrite_slot(*expr_span) else {
                        return;
                    };
                    builder.html.push_str(&format!(
                        " data-solarix-attr-{slot_id}=\"solarix:v1:attr:{}\"",
                        attr.name
                    ));
                    let el = self.client_element_handle(builder, &mut handle, path);
                    builder.actions.push(format!(
                        "{el}.remove_attribute(\"data-solarix-attr-{slot_id}\").unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
                    ));
                    if let Some(property) = dom_boolean_property(&attr.name) {
                        builder.actions.push(format!(
                            "::solarix_dom::effect({{\n    let __solarix_element = {el}.clone();\n    move || {{\n        let __solarix_value: bool = {rewritten};\n        __solarix_element\n            .set_property_bool(\"{property}\", __solarix_value)\n            .unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));\n    }}\n}}).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
                        ));
                    } else if let Some(property) = dom_integer_property(&attr.name) {
                        builder.actions.push(format!(
                            "::solarix_dom::effect({{\n    let __solarix_element = {el}.clone();\n    move || {{\n        let __solarix_value: i32 = {rewritten};\n        __solarix_element\n            .set_property_i32(\"{property}\", __solarix_value)\n            .unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));\n    }}\n}}).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
                        ));
                    } else if is_boolean_attribute(&attr.name) {
                        builder.actions.push(format!(
                            "::solarix_dom::effect({{\n    let __solarix_element = {el}.clone();\n    move || {{\n        let __solarix_value: bool = {rewritten};\n        __solarix_element\n            .set_boolean_attribute(\"{}\", __solarix_value)\n            .unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));\n    }}\n}}).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));",
                            attr.name
                        ));
                    } else if dom_string_property(&attr.name) {
                        builder.actions.push(format!(
                            "::solarix_dom::effect({{\n    let __solarix_element = {el}.clone();\n    move || {{\n        let __solarix_value = {rewritten};\n        __solarix_element\n            .set_property_string(\"{}\", &::std::format!(\"{{}}\", __solarix_value))\n            .unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));\n    }}\n}}).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));",
                            attr.name
                        ));
                    } else {
                        builder.actions.push(format!(
                            "::solarix_dom::effect({{\n    let __solarix_element = {el}.clone();\n    move || {{\n        let __solarix_value = {rewritten};\n        __solarix_element\n            .set_attribute(\"{}\", &::std::format!(\"{{}}\", __solarix_value))\n            .unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));\n    }}\n}}).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));",
                            attr.name
                        ));
                    }
                }
            }
        }

        if element.void {
            builder.html.push('>');
            return;
        }
        if element.self_closing {
            builder.html.push_str("></");
            builder.html.push_str(&element.name);
            builder.html.push('>');
            return;
        }
        builder.html.push('>');
        self.client_emit_nodes(builder, &element.children, path, 0);
        builder.html.push_str("</");
        builder.html.push_str(&element.name);
        builder.html.push('>');
    }

    fn client_emit_component(&mut self, builder: &mut ClientBuilder, component: &Component) {
        if let Some(context) = provider_context(component) {
            let context = context.to_owned();
            self.client_emit_provider(builder, component, &context);
            return;
        }
        if is_router_component(component) {
            self.client_emit_router(builder, component);
            return;
        }
        let id = self.next_slot;
        self.next_slot += 1;
        let start_marker = format!("solarix:v1:rs{id}");
        let end_marker = format!("solarix:v1:re{id}");
        builder
            .html
            .push_str(&format!("<!--{start_marker}--><!--{end_marker}-->"));
        builder.resolutions.push(format!(
            "let __solarix_rs_{id} = ::solarix_dom::find_marker(&__solarix_root, \"{start_marker}\").unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
        ));
        builder.resolutions.push(format!(
            "let __solarix_re_{id} = ::solarix_dom::find_marker(&__solarix_root, \"{end_marker}\").unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
        ));

        let mut fields = Vec::new();
        for attr in &component.attrs {
            if self.failed {
                return;
            }
            match &attr.value {
                AttrValue::Empty => {}
                AttrValue::Spread { .. } => {
                    self.error(
                        attr.span,
                        "E-SPREAD-COMPONENT",
                        "prop spreading on components is not supported in v0.3.0; spread native element attributes instead",
                    );
                    return;
                }
                AttrValue::Static { value } => {
                    fields.push(format!("{}: {}", attr.name, rust_string_literal(value)));
                }
                AttrValue::Dynamic { expr_span, .. } => {
                    let Some((rewritten, _)) = self.rewrite_slot(*expr_span) else {
                        return;
                    };
                    fields.push(format!("{}: ({rewritten})", attr.name));
                }
            }
        }
        if !component.children.is_empty() {
            let fragment = self.client_fragment(&component.children);
            if self.failed {
                return;
            }
            fields.push(format!(
                "children: ::solarix_dom::Children::deferred(move || {fragment})"
            ));
        }
        let fields = fields.join(", ");
        builder.actions.push(format!(
            "::solarix_dom::handle_result(::solarix_dom::component_range(&__solarix_rs_{id}, &__solarix_re_{id}, move || {{\n    let __solarix_scope = ::solarix_dom::child_scope().unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));\n    let __solarix_scope_guard = __solarix_scope.install();\n    let __solarix_component = {}({} {{ {fields} }});\n    drop(__solarix_scope_guard);\n    ::solarix_dom::attach_owner(__solarix_component, __solarix_scope)\n}}));",
            component.path, component.props_type
        ));
    }

    fn provider_value(&mut self, component: &Component) -> Option<String> {
        let mut value = None;
        for attr in &component.attrs {
            if self.failed {
                return None;
            }
            if attr.name != "value" {
                self.error(
                    attr.span,
                    "E-PROVIDER-ATTR",
                    "context providers accept only the `value` prop",
                );
                return None;
            }
            if value.is_some() {
                self.error(
                    attr.span,
                    "E-PROVIDER-ATTR",
                    "context providers accept one `value` prop",
                );
                return None;
            }
            match &attr.value {
                AttrValue::Spread { .. } => {
                    self.error(
                        attr.span,
                        "E-SPREAD-COMPONENT",
                        "prop spreading on context providers is not supported",
                    );
                    return None;
                }
                AttrValue::Static { value: text } => {
                    value = Some(rust_string_literal(text));
                }
                AttrValue::Dynamic { expr_span, .. } => {
                    let (rewritten, _) = self.rewrite_slot(*expr_span)?;
                    value = Some(format!("({rewritten})"));
                }
                AttrValue::Empty => {
                    self.error(
                        attr.span,
                        "E-PROVIDER-VALUE",
                        "the `value` prop needs an expression",
                    );
                    return None;
                }
            }
        }
        if value.is_none() {
            self.error(
                component.span,
                "E-PROVIDER-VALUE",
                "context providers require a `value` prop",
            );
            return None;
        }
        value
    }

    fn client_emit_provider(
        &mut self,
        builder: &mut ClientBuilder,
        component: &Component,
        context: &str,
    ) {
        let Some(value) = self.provider_value(component) else {
            return;
        };
        let id = self.next_slot;
        self.next_slot += 1;
        let start_marker = format!("solarix:v1:rs{id}");
        let end_marker = format!("solarix:v1:re{id}");
        builder
            .html
            .push_str(&format!("<!--{start_marker}--><!--{end_marker}-->"));
        builder.resolutions.push(format!(
            "let __solarix_rs_{id} = ::solarix_dom::find_marker(&__solarix_root, \"{start_marker}\").unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
        ));
        builder.resolutions.push(format!(
            "let __solarix_re_{id} = ::solarix_dom::find_marker(&__solarix_root, \"{end_marker}\").unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
        ));
        let fragment = self.client_fragment(&component.children);
        if self.failed {
            return;
        }
        builder.actions.push(format!(
            "::solarix_dom::handle_result(::solarix_dom::component_range(&__solarix_rs_{id}, &__solarix_re_{id}, move || {{\n    let __solarix_scope = ::solarix_dom::child_scope().unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));\n    let __solarix_scope_guard = __solarix_scope.install();\n    let __solarix_context = ({context}).clone();\n    let __solarix_props = ::solarix::ContextProviderProps {{ value: {value}, children: ::solarix::Children::deferred(move || {fragment}) }};\n    let ::solarix::ContextProviderProps {{ value: __solarix_value, children: __solarix_children }} = __solarix_props;\n    ::solarix_dom::install_context(&__solarix_scope, __solarix_context.id(), ::std::rc::Rc::new(__solarix_value)).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));\n    let __solarix_component = __solarix_children.into_fragment();\n    drop(__solarix_scope_guard);\n    ::solarix_dom::attach_owner(__solarix_component, __solarix_scope)\n}}));"
        ));
    }

    fn client_emit_router(&mut self, builder: &mut ClientBuilder, component: &Component) {
        let Some(routes) = self.extract_router_routes(component) else {
            return;
        };
        let id = self.next_slot;
        self.next_slot += 1;
        let start_marker = format!("solarix:v1:rs{id}");
        let end_marker = format!("solarix:v1:re{id}");
        builder
            .html
            .push_str(&format!("<!--{start_marker}--><!--{end_marker}-->"));
        builder.resolutions.push(format!(
            "let __solarix_rs_{id} = ::solarix_dom::find_marker(&__solarix_root, \"{start_marker}\").unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
        ));
        builder.resolutions.push(format!(
            "let __solarix_re_{id} = ::solarix_dom::find_marker(&__solarix_root, \"{end_marker}\").unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));"
        ));
        let entries = routes
            .iter()
            .map(|route| {
                let guard = match &route.guard {
                    Some(expr) => format!("::std::option::Option::Some({expr})"),
                    None => "::std::option::Option::None".to_owned(),
                };
                format!(
                    "::solarix_dom::router::Route {{ path: {}, page: ({}), scroll: ({}), guard: {} }}",
                    rust_string_literal(&route.path),
                    route.page,
                    route.scroll,
                    guard
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        builder.actions.push(format!(
            "::solarix_dom::handle_result(::solarix_dom::range_effect(&__solarix_rs_{id}, &__solarix_re_{id}, move || {{\n    ::solarix_dom::router::render_router(::std::vec![{entries}]).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error))\n}}));"
        ));
    }

    fn client_emit_link(
        &mut self,
        builder: &mut ClientBuilder,
        component: &Component,
        path: &[usize],
    ) {
        let Some(href) = self.extract_link_href(component) else {
            return;
        };
        builder.html.push_str("<a");
        builder.html.push_str(" href=\"");
        builder.html.push_str(&escape_attr(&href));
        builder.html.push('"');
        let mut handle: Option<String> = None;
        let el = self.client_element_handle(builder, &mut handle, path);
        builder.actions.push(format!(
            "::solarix_dom::listen(&{el}, \"click\", move |__solarix_event| ::solarix_dom::router::handle_link_click({}, &__solarix_event)).unwrap_or_else(|__solarix_error| ::solarix_dom::throw(__solarix_error));",
            rust_string_literal(&href)
        ));
        builder.html.push('>');
        self.client_emit_nodes(builder, &component.children, path, 0);
        builder.html.push_str("</a>");
    }

    // -----------------------------------------------------------------
    // SSR code generation
    // -----------------------------------------------------------------

    fn ssr_fragment(&mut self, nodes: &[Node]) -> String {
        let mut builder = SsrBuilder::default();
        self.ssr_emit_nodes(&mut builder, nodes);
        if self.failed {
            return String::new();
        }
        let mut code = String::new();
        code.push_str("{\n");
        code.push_str("    let mut __solarix_html = ::std::string::String::with_capacity(64);\n");
        for statement in &builder.statements {
            push_indented(&mut code, statement, 1);
        }
        code.push_str("    ::solarix_ssr::finish_html(__solarix_html)\n}");
        code
    }

    fn ssr_push(&self, builder: &mut SsrBuilder, html: &str) {
        builder.statements.push(format!(
            "__solarix_html.push_str({});",
            rust_string_literal(html)
        ));
    }

    fn ssr_emit_nodes(&mut self, builder: &mut SsrBuilder, nodes: &[Node]) {
        walk_nodes(nodes, |node| {
            if self.failed {
                return;
            }
            match node {
                Node::Text { text, .. } => {
                    if !text.is_empty() {
                        self.ssr_push(builder, &escape_text(text));
                    }
                }
                Node::Slot { expr_span, .. } => {
                    let Some((rewritten, markup_count)) = self.rewrite_slot(*expr_span) else {
                        return;
                    };
                    let trimmed = self.source[expr_span.start..expr_span.end].trim();
                    let kind = if markup_count > 0 {
                        SlotKind::Range
                    } else if is_children_expr(trimmed) {
                        SlotKind::Children
                    } else {
                        SlotKind::Text
                    };
                    let id = self.next_slot;
                    self.next_slot += 1;
                    match kind {
                        SlotKind::Text => {
                            self.ssr_push(builder, &format!("<!--solarix:v1:t{id}-->"));
                            let temp = builder.next_temp;
                            builder.next_temp += 1;
                            builder.statements.push(format!(
                                "let __solarix_value_{temp} = ::std::format!(\"{{}}\", {rewritten});"
                            ));
                            builder.statements.push(format!(
                                "__solarix_html.push_str(&::solarix_ssr::escape_text(&__solarix_value_{temp}));"
                            ));
                            self.ssr_push(builder, &format!("<!--solarix:v1:te{id}-->"));
                        }
                        SlotKind::Range => {
                            self.ssr_push(builder, &format!("<!--solarix:v1:rs{id}-->"));
                            builder.statements.push(format!(
                                "::solarix_ssr::push_trusted_html(&mut __solarix_html, ::solarix_ssr::TrustedHtml::from_trusted_string({rewritten}));"
                            ));
                            self.ssr_push(builder, &format!("<!--solarix:v1:re{id}-->"));
                        }
                        SlotKind::Children => {
                            self.ssr_push(builder, &format!("<!--solarix:v1:rs{id}-->"));
                            builder.statements.push(format!(
                                "::solarix_ssr::push_trusted_html(&mut __solarix_html, ({rewritten}).into());"
                            ));
                            self.ssr_push(builder, &format!("<!--solarix:v1:re{id}-->"));
                        }
                    }
                }
                Node::Element(element) => self.ssr_emit_element(builder, element),
                Node::Component(component) => self.ssr_emit_component(builder, component),
            }
        });
    }

    fn ssr_emit_element(&mut self, builder: &mut SsrBuilder, element: &Element) {
        self.ssr_push(builder, &format!("<{}", element.name));
        for attr in &element.attrs {
            if self.failed {
                return;
            }
            if let Some(event) = event_name(&attr.name) {
                let _ = event;
                let _slot_id = self.next_slot;
                self.next_slot += 1;
                // Event handlers are attached on the client; SSR omits them.
                continue;
            }
            match &attr.value {
                AttrValue::Spread { expr_span } => {
                    let Some((rewritten, _)) = self.rewrite_slot(*expr_span) else {
                        return;
                    };
                    builder.statements.push(format!(
                        "::solarix::spread_props(&({rewritten}), |__solarix_name, __solarix_value| {{\n    __solarix_html.push(char::from(34u8));\n    __solarix_html.push_str(__solarix_name);\n    __solarix_html.push_str(\"=\\\"\");\n    let __solarix_text = if let Some(__v) = __solarix_value.downcast_ref::<bool>() {{\n        if *__v {{ ::std::string::String::from(\"true\") }} else {{ ::std::string::String::from(\"false\") }}\n    }} else if let Some(__v) = __solarix_value.downcast_ref::<i32>() {{\n        ::std::format!(\"{{}}\", __v)\n    }} else if let Some(__v) = __solarix_value.downcast_ref::<String>() {{\n        __v.clone()\n    }} else if let Some(__v) = __solarix_value.downcast_ref::<&'static str>() {{\n        ::std::string::String::from(*__v)\n    }} else {{\n        ::std::panic!(\"unsupported spread prop value type for `{{}}`: expected bool, i32, String, or &'static str\", __solarix_name)\n    }};\n    __solarix_html.push_str(&::solarix_ssr::escape_attr(&__solarix_text));\n    __solarix_html.push(char::from(34u8));\n}});"
                    ));
                }
                AttrValue::Empty => {
                    self.ssr_push(builder, &format!(" {}", attr.name));
                }
                AttrValue::Static { value } => {
                    self.ssr_push(
                        builder,
                        &format!(" {}=\"{}\"", attr.name, escape_attr(value)),
                    );
                }
                AttrValue::Dynamic { expr_span, .. } => {
                    let _slot_id = self.next_slot;
                    self.next_slot += 1;
                    let Some((rewritten, _)) = self.rewrite_slot(*expr_span) else {
                        return;
                    };
                    let temp = builder.next_temp;
                    builder.next_temp += 1;
                    if is_boolean_attribute(&attr.name) {
                        builder
                            .statements
                            .push(format!("let __solarix_value_{temp}: bool = {rewritten};"));
                        builder.statements.push(format!(
                            "if __solarix_value_{temp} {{\n    __solarix_html.push_str(\" {}\");\n}}",
                            attr.name
                        ));
                    } else {
                        builder.statements.push(format!(
                            "let __solarix_value_{temp} = ::std::format!(\"{{}}\", {rewritten});"
                        ));
                        self.ssr_push(builder, &format!(" {}=\"", attr.name));
                        builder.statements.push(format!(
                            "__solarix_html.push_str(&::solarix_ssr::escape_attr(&__solarix_value_{temp}));"
                        ));
                        self.ssr_push(builder, "\"");
                    }
                }
            }
        }
        if element.void {
            self.ssr_push(builder, ">");
            return;
        }
        self.ssr_push(builder, ">");
        self.ssr_emit_nodes(builder, &element.children);
        self.ssr_push(builder, &format!("</{}>", element.name));
    }

    fn ssr_emit_component(&mut self, builder: &mut SsrBuilder, component: &Component) {
        if let Some(context) = provider_context(component) {
            let context = context.to_owned();
            self.ssr_emit_provider(builder, component, &context);
            return;
        }
        if is_router_component(component) {
            self.ssr_emit_router(builder, component);
            return;
        }
        if is_link_component(component) {
            self.ssr_emit_link(builder, component);
            return;
        }
        let component_slot = self.next_slot;
        self.next_slot += 1;
        self.ssr_push(builder, &format!("<!--solarix:v1:rs{component_slot}-->"));
        let mut fields = Vec::new();
        for attr in &component.attrs {
            if self.failed {
                return;
            }
            match &attr.value {
                AttrValue::Empty => {}
                AttrValue::Spread { .. } => {
                    self.error(
                        attr.span,
                        "E-SPREAD-COMPONENT",
                        "prop spreading on components is not supported in v0.3.0; spread native element attributes instead",
                    );
                    return;
                }
                AttrValue::Static { value } => {
                    fields.push(format!("{}: {}", attr.name, rust_string_literal(value)));
                }
                AttrValue::Dynamic { expr_span, .. } => {
                    let Some((rewritten, _)) = self.rewrite_slot(*expr_span) else {
                        return;
                    };
                    fields.push(format!("{}: ({rewritten})", attr.name));
                }
            }
        }
        if !component.children.is_empty() {
            let fragment = self.ssr_fragment(&component.children);
            if self.failed {
                return;
            }
            fields.push(format!(
                "children: ::solarix_ssr::Children::from_trusted_html({fragment})"
            ));
        }
        let fields = fields.join(", ");
        builder.statements.push(format!(
            "::solarix_ssr::push_trusted_html(&mut __solarix_html, ::solarix_ssr::TrustedHtml::from_trusted_string({}({} {{ {fields} }})));",
            component.path, component.props_type
        ));
        self.ssr_push(builder, &format!("<!--solarix:v1:re{component_slot}-->"));
    }

    fn ssr_emit_provider(
        &mut self,
        builder: &mut SsrBuilder,
        component: &Component,
        context: &str,
    ) {
        let Some(value) = self.provider_value(component) else {
            return;
        };
        let component_slot = self.next_slot;
        self.next_slot += 1;
        self.ssr_push(builder, &format!("<!--solarix:v1:rs{component_slot}-->"));
        let fragment = self.ssr_fragment(&component.children);
        if self.failed {
            return;
        }
        builder.statements.push(format!(
            "let __solarix_context = ({context}).clone();\n    let __solarix_props = ::solarix::ContextProviderProps {{ value: {value}, children: ::solarix::Children::deferred(move || {{ {fragment} }}) }};\n    let ::solarix::ContextProviderProps {{ value: __solarix_value, children: __solarix_children }} = __solarix_props;\n    ::solarix_ssr::push_trusted_html(&mut __solarix_html, ::solarix_ssr::TrustedHtml::from_trusted_string(::solarix::reactivity::Context::provide(&__solarix_context, __solarix_value, || {{ let mut __solarix_provided = ::std::string::String::new(); ::solarix_ssr::push_children(&mut __solarix_provided, __solarix_children); __solarix_provided }})));"
        ));
        self.ssr_push(builder, &format!("<!--solarix:v1:re{component_slot}-->"));
    }

    fn ssr_emit_router(&mut self, builder: &mut SsrBuilder, component: &Component) {
        let Some(routes) = self.extract_router_routes(component) else {
            return;
        };
        let component_slot = self.next_slot;
        self.next_slot += 1;
        self.ssr_push(builder, &format!("<!--solarix:v1:rs{component_slot}-->"));
        let entries = routes
            .iter()
            .map(|route| {
                let guard = match &route.guard {
                    Some(expr) => format!("::std::option::Option::Some({expr})"),
                    None => "::std::option::Option::None".to_owned(),
                };
                format!(
                    "::solarix_ssr::Route {{ path: {}, page: || ::solarix_ssr::into_trusted_html(({})()), scroll: ({}), guard: {} }}",
                    rust_string_literal(&route.path),
                    route.page,
                    route.scroll,
                    guard
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        builder.statements.push(format!(
            "::solarix_ssr::push_trusted_html(&mut __solarix_html, ::solarix_ssr::render_router(&[{entries}]));"
        ));
        self.ssr_push(builder, &format!("<!--solarix:v1:re{component_slot}-->"));
    }

    fn ssr_emit_link(&mut self, builder: &mut SsrBuilder, component: &Component) {
        let Some(href) = self.extract_link_href(component) else {
            return;
        };
        self.ssr_push(builder, "<a");
        self.ssr_push(builder, &format!(" href=\"{}\"", escape_attr(&href)));
        self.ssr_push(builder, ">");
        self.ssr_emit_nodes(builder, &component.children);
        self.ssr_push(builder, "</a>");
    }

    fn emit_markup(&mut self, node: &Node) -> String {
        // ROUTER_SPEC §5.1: exactly one Router per application root template.
        if count_router_components(node) > 1 {
            self.error(
                node.span(),
                "E-ROUTE-MULTIPLE-ROUTERS",
                "an application root may contain only one `<Router>`; move nested routers into page components",
            );
            self.failed = true;
            return String::new();
        }
        match self.target {
            Target::Client => self.client_fragment(std::slice::from_ref(node)),
            Target::Ssr => self.ssr_fragment(std::slice::from_ref(node)),
        }
    }
}

#[derive(Clone)]
struct RouteSpec {
    path: String,
    page: String,
    scroll: String,
    guard: Option<String>,
    path_span: Span,
    route_span: Span,
}

fn last_component_segment(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

fn provider_context(component: &Component) -> Option<&str> {
    component.path.strip_suffix(".Provider")
}

fn is_router_component(component: &Component) -> bool {
    last_component_segment(&component.path) == "Router"
}

fn count_router_components(node: &Node) -> usize {
    match node {
        Node::Element(element) => element.children.iter().map(count_router_components).sum(),
        Node::Component(component) => {
            let own = usize::from(is_router_component(component));
            own + component
                .children
                .iter()
                .map(count_router_components)
                .sum::<usize>()
        }
        _ => 0,
    }
}

fn is_route_component(component: &Component) -> bool {
    last_component_segment(&component.path) == "Route"
}

fn is_link_component(component: &Component) -> bool {
    last_component_segment(&component.path) == "Link"
}

fn push_indented(out: &mut String, text: &str, levels: usize) {
    let pad = "    ".repeat(levels);
    for line in text.lines() {
        out.push_str(&pad);
        out.push_str(line);
        out.push('\n');
    }
}

fn path_literal(path: &[usize]) -> String {
    let joined = path
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!("[{joined}]")
}

fn is_children_expr(trimmed: &str) -> bool {
    let Some(prefix) = trimmed.strip_suffix(".children") else {
        return false;
    };
    if prefix.is_empty() {
        return false;
    }
    let mut first = true;
    for ch in prefix.chars() {
        if first {
            if !(ch.is_alphabetic() || ch == '_') {
                return false;
            }
            first = false;
        } else if !(ch.is_alphanumeric() || ch == '_' || ch == '.') {
            return false;
        }
    }
    true
}

fn dom_string_property(name: &str) -> bool {
    matches!(name, "value")
}

fn dom_boolean_property(name: &str) -> Option<&'static str> {
    match name {
        "checked" => Some("checked"),
        "disabled" => Some("disabled"),
        "selected" => Some("selected"),
        "required" => Some("required"),
        "multiple" => Some("multiple"),
        "readOnly" | "readonly" => Some("readOnly"),
        _ => None,
    }
}

fn dom_integer_property(name: &str) -> Option<&'static str> {
    match name {
        "tabIndex" => Some("tabIndex"),
        "maxLength" => Some("maxLength"),
        "minLength" => Some("minLength"),
        _ => None,
    }
}

/// Conservative check for a Rust qualified path `<T as Trait>::item` at `start`.
fn looks_like_qualified_path(source: &str, start: usize, end: usize) -> bool {
    let end = end.min(source.len());
    let mut i = start + 1; // position after '<'
    if i >= end {
        return false;
    }

    // 1. Read the type: an identifier possibly followed by generics `<...>`,
    //    or an associated-path segment `<Type>::Item` / `<Type as Trait>::Item`.
    if !read_qualified_type(source, &mut i, end) {
        return false;
    }
    while i < end && source[i..].chars().next().unwrap().is_ascii_whitespace() {
        i += 1;
    }

    // 2. Optional `<Type as Trait>` form. The closing `>` belongs before the
    // associated `::Item` segment in Rust's qualified-path grammar.
    if i + 2 <= end && &source[i..i + 2] == "as" {
        i += 2;
        while i < end && source[i..].chars().next().unwrap().is_ascii_whitespace() {
            i += 1;
        }
        if !read_ident(source, &mut i, end) {
            return false;
        }
    }
    while i < end && source[i..].chars().next().unwrap().is_ascii_whitespace() {
        i += 1;
    }
    if i >= end || !source[i..].starts_with('>') {
        return false;
    }
    i += 1;

    // A qualified path has an associated segment after the closing `>`.
    while i < end && source[i..].chars().next().unwrap().is_ascii_whitespace() {
        i += 1;
    }
    if i + 2 > end || &source[i..i + 2] != "::" {
        return false;
    }
    i += 2;
    read_ident(source, &mut i, end)
}

/// Reads a qualified type starting at `i`, advancing `i` past it.
///
/// A type is an identifier, optionally followed by `::` segments and/or a
/// turbofish `<...>` suffix. Nested generics are balanced manually so that
/// `<Vec<u8> as IntoIterator>::Item` is parsed as a single type.
fn read_qualified_type(source: &str, i: &mut usize, end: usize) -> bool {
    if !read_ident(source, i, end) {
        return false;
    }
    loop {
        while *i < end && source[*i..].chars().next().unwrap().is_ascii_whitespace() {
            *i += 1;
        }
        if *i + 2 <= end && &source[*i..*i + 2] == "::" {
            *i += 2;
            while *i < end && source[*i..].chars().next().unwrap().is_ascii_whitespace() {
                *i += 1;
            }
            if !read_ident(source, i, end) {
                return false;
            }
            continue;
        }
        if *i < end && source[*i..].starts_with('<') {
            if !read_turbofish(source, i, end) {
                return false;
            }
            continue;
        }
        break;
    }
    true
}

/// Reads a turbofish `<...>` generics list, balancing nested brackets.
fn read_turbofish(source: &str, i: &mut usize, end: usize) -> bool {
    assert!(source[*i..].starts_with('<'));
    let mut depth = 0;
    while *i < end {
        let ch = source[*i..].chars().next().unwrap();
        match ch {
            '<' => {
                depth += 1;
                *i += ch.len_utf8();
            }
            '>' => {
                depth -= 1;
                *i += ch.len_utf8();
                if depth == 0 {
                    return true;
                }
            }
            _ => {
                *i += ch.len_utf8();
            }
        }
    }
    false
}

/// Reads a Rust identifier (identifier or path segment) starting at `i`,
/// advancing `i` past it.
fn read_ident(source: &str, i: &mut usize, end: usize) -> bool {
    let start = *i;
    while *i < end {
        let ch = source[*i..].chars().next().unwrap();
        if ch.is_alphanumeric() || ch == '_' {
            *i += ch.len_utf8();
        } else {
            break;
        }
    }
    *i > start
}

/// Diagnoses unsupported expression result categories in a slot's inner
/// content (the text between `{` and `}`, braces excluded).
///
/// Returns `None` when the content may be a valid expression (passed to
/// `rustc` for type-level validation). Returns `Some(category)` for the four
/// syntactic categories that are errors in v0.1.0:
///
/// 1. Empty slot — `{}` (only whitespace or nothing).
/// 2. Top-level assignment — `{ x = y }` (`=` not part of `==`, `=>`, `>=`,
///    `<=`, `!=`).
/// 3. Unit-producing block — last statement ends in `;` with no final
///    expression (`{ let a = 1; }`, `{ foo(); }`).
/// 4. Items-only block — top level consists solely of item declarations with
///    no final expression (`{ fn f() {} }`, `{ struct S; }`, `{ use x; }`).
///
/// Anything ambiguous is passed to `rustc` — no false positives.
fn unsupported_slot_category(inner: &str) -> Option<&'static str> {
    let trimmed = inner.trim();

    // 1. Empty slot
    if trimmed.is_empty() {
        return Some("empty slot `{}`");
    }

    // 4. Items-only block: starts with an item keyword and contains no
    //    top-level expression after the items.
    if is_items_only_block(trimmed) {
        return Some("items-only block (no final expression)");
    }

    // 3. Unit-producing block: ends with `;` and no final expression.
    if trimmed.ends_with(';') && !contains_top_level_expr_after_semicolon(trimmed) {
        return Some("unit-producing block (statement ends in `;`)");
    }

    // 2. Top-level assignment: a `=` at nesting level 0 that is not part of
    //    `==`, `=>`, `>=`, `<=`, `!=`, and is not part of a `let`/`mut`
    //    declaration.
    if has_top_level_assignment(trimmed) {
        return Some("top-level assignment expression");
    }

    None
}

/// True when `s` consists solely of top-level item declarations with no
/// final expression. Conservative: only triggers when the first non-ws
/// token is an item keyword and there is no `;`-separated expression after
/// the items.
fn is_items_only_block(s: &str) -> bool {
    let first_word = s.split_whitespace().next().unwrap_or("");
    let is_item_keyword = matches!(
        first_word,
        "fn" | "struct"
            | "enum"
            | "impl"
            | "trait"
            | "mod"
            | "use"
            | "const"
            | "static"
            | "type"
            | "macro"
    );
    if !is_item_keyword {
        return false;
    }
    // No final expression: after the last `;` (or end), only whitespace.
    let last_semi = s.rfind(';');
    match last_semi {
        Some(idx) => s[idx + 1..].trim().is_empty(),
        None => s.trim().ends_with('{') || s.trim().ends_with('}'),
    }
}

/// True when `s` ends with `;` and there is no expression after the last
/// top-level `;`. Conservative: requires at least one `;` and nothing but
/// whitespace after it.
fn contains_top_level_expr_after_semicolon(s: &str) -> bool {
    let mut last_semi: Option<usize> = None;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut in_raw_string = false;
    let mut chars = s.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        if in_raw_string {
            if ch == '#' {
                // count hashes — handled simplistically
            } else if ch == '"' {
                // crude: look for closing " followed by same # count
                in_raw_string = false;
            }
            continue;
        }
        if in_string {
            if ch == '\\' {
                chars.next();
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ';' if depth == 0 => last_semi = Some(i),
            _ => {}
        }
    }
    match last_semi {
        Some(idx) => !s[idx + 1..].trim().is_empty(),
        None => false,
    }
}

/// True when `s` contains a `=` at nesting level 0 that is not part of
/// `==`, `=>`, `>=`, `<=`, `!=`, and is not part of a `let`/`mut`
/// declaration. Conservative: the `=` must be preceded by an identifier
/// character (not whitespace, not a keyword).
fn has_top_level_assignment(s: &str) -> bool {
    let mut depth = 0usize;
    let mut in_string = false;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let ch = s[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();
        if in_string {
            if ch == '\\' {
                i += ch_len;
                if i < bytes.len() {
                    i += s[i..].chars().next().unwrap().len_utf8();
                }
            } else if ch == '"' {
                in_string = false;
            }
            i += ch_len;
            continue;
        }
        match ch {
            '"' => in_string = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            '=' if depth == 0 => {
                // Not part of comparison operators (==, =>, >=, <=, !=).
                let next = s[i + ch_len..].chars().next();
                let is_comparison = matches!(next, Some('=') | Some('>'))
                    || matches!(
                        s[..i].chars().next_back(),
                        Some('!') | Some('<') | Some('>')
                    );
                if is_comparison {
                    if matches!(next, Some('=') | Some('>')) {
                        i += ch_len;
                    }
                    i += ch_len;
                    continue;
                }
                // Not part of a `let x =` declaration: if `let ` appears
                // between the last `;` (or start) and this `=`, it's a
                // declaration, not an expression assignment.
                let block_start = s[..i].rfind(';').map_or(0, |idx| idx + 1);
                let decl_region = &s[block_start..i];
                let is_let_decl = decl_region.trim_start().starts_with("let ")
                    || decl_region.trim_start().starts_with("mut ");
                if !is_let_decl {
                    return true;
                }
            }
            _ => {}
        }
        i += ch_len;
    }
    false
}

fn looks_like_ambiguous_angle(source: &str, start: usize, end: usize) -> bool {
    let end = end.min(source.len());
    let Some(open_end_relative) = source[start..end].find('>') else {
        return false;
    };
    let rest_start = start + open_end_relative + 1;
    let rest = &source[rest_start..end];
    let Some(next) = rest.trim_start().chars().next() else {
        return false;
    };
    if !next.is_alphanumeric() && next != '_' {
        return false;
    }
    let semicolon = rest.find(';');
    let closing_tag = rest.find("</");
    semicolon.is_some_and(|semi| closing_tag.is_none_or(|close| semi < close))
}
