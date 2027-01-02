//! Markup AST and recursive-descent parser for the v0.1.0 grammar.

use crate::codegen::{Diagnostic, DiagnosticSink};
use crate::lex::{event_name, find_matching_brace, is_void_element, normalize_text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub enum AttrValue {
    /// Attribute without a value (`disabled`).
    Empty,
    /// Quoted string literal (`class="panel"`).
    Static { value: String },
    /// Rust expression inside braces (`{name.get()}`).
    Dynamic { expr_span: Span },
    /// Prop/attribute spread (`{...props}`) lowered to `spread_props`.
    Spread { expr_span: Span },
}

#[derive(Debug, Clone)]
pub struct Attr {
    pub name: String,
    pub value: AttrValue,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<Attr>,
    pub children: Vec<Node>,
    pub self_closing: bool,
    pub void: bool,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Component {
    pub path: String,
    pub props_type: String,
    pub attrs: Vec<Attr>,
    pub children: Vec<Node>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Node {
    Element(Element),
    Component(Component),
    Text { text: String, span: Span },
    Slot { expr_span: Span, span: Span },
}

impl Node {
    pub fn span(&self) -> Span {
        match self {
            Self::Element(element) => element.span,
            Self::Component(component) => component.span,
            Self::Text { span, .. } | Self::Slot { span, .. } => *span,
        }
    }
}

pub(crate) struct Parser<'a, 'd> {
    source: &'a str,
    file: &'a str,
    diagnostics: &'d mut DiagnosticSink,
}

impl<'a, 'd> Parser<'a, 'd> {
    pub(crate) fn new(source: &'a str, file: &'a str, diagnostics: &'d mut DiagnosticSink) -> Self {
        Self {
            source,
            file,
            diagnostics,
        }
    }

    fn error(&mut self, span: Span, code: &'static str, message: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::at(self.file, self.source, span, code, message));
    }

    fn bytes(&self) -> &[u8] {
        self.source.as_bytes()
    }

    fn skip_ws(&self, mut i: usize) -> usize {
        let bytes = self.bytes();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        i
    }

    /// Parses an element or component starting at `<` at `start`.
    pub(crate) fn parse_element(&mut self, start: usize) -> Result<Node, ()> {
        let source = self.source;
        let bytes = source.as_bytes();
        if start >= bytes.len() || bytes[start] != b'<' {
            self.error(
                Span { start, end: start },
                "E-INVALID_TAG",
                "expected '<' to start an element",
            );
            return Err(());
        }
        let i = start + 1;
        let (name, name_end) = self.parse_tag_name(i).ok_or_else(|| {
            self.error(
                Span {
                    start,
                    end: (start + 1).min(self.source.len()),
                },
                "E-INVALID_TAG",
                "expected a tag name after '<'",
            );
        })?;
        let component = self.classify_tag(
            &name,
            Span {
                start,
                end: name_end,
            },
        )?;

        let mut attrs = Vec::new();
        let mut seen = Vec::<String>::new();
        let mut i = name_end;
        let self_closing;
        let open_end;
        loop {
            i = self.skip_ws(i);
            if i >= bytes.len() {
                self.error(
                    Span {
                        start,
                        end: name_end,
                    },
                    "E-UNTERMINATED_TAG",
                    format!("element <{name}> is never closed"),
                );
                return Err(());
            }
            if bytes[i] == b'>' {
                self_closing = false;
                open_end = i + 1;
                break;
            }
            if bytes[i] == b'/' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'>' {
                    self_closing = true;
                    open_end = i + 2;
                    break;
                }
                self.error(
                    Span {
                        start: i,
                        end: i + 1,
                    },
                    "E-INVALID_ATTR",
                    "expected '/>' to close a self-closing element",
                );
                return Err(());
            }
            let attr = self.parse_attr(i, component)?;
            if !attr.name.is_empty() && seen.iter().any(|existing| existing == &attr.name) {
                self.error(
                    attr.span,
                    "E-DUPLICATE_ATTR",
                    format!("duplicate attribute or prop `{}`", attr.name),
                );
                return Err(());
            }
            if !attr.name.is_empty() {
                seen.push(attr.name.clone());
            }
            i = attr.span.end;
            attrs.push(attr);
        }

        let span_start = start;
        if component {
            let component = Component {
                props_type: props_type_for(&name),
                path: name,
                attrs,
                children: Vec::new(),
                span: Span {
                    start: span_start,
                    end: open_end,
                },
            };
            if self_closing {
                return Ok(Node::Component(component));
            }
            let (children, close_end) = self.parse_children(&component.path, component.span)?;
            let mut component = component;
            component.children = children;
            component.span.end = close_end;
            return Ok(Node::Component(component));
        }

        let void = is_void_element(&name);
        if void || self_closing {
            let mut element = Element {
                name: name.clone(),
                attrs,
                children: Vec::new(),
                self_closing,
                void,
                span: Span {
                    start: span_start,
                    end: open_end,
                },
            };
            if void && !self_closing {
                element.self_closing = false;
                // Scan ahead for explicit closing tag on void element (e.g., <input>...</input>)
                let mut j = open_end;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                // Look for closing tag, skipping over any content (text, elements, expressions)
                // We need to track nesting level for nested elements
                let mut nesting = 0;
                while j < bytes.len() {
                    if bytes[j] == b'<' && j + 1 < bytes.len() {
                        if bytes[j + 1] == b'/' {
                            // Potential closing tag
                            let close_start = j;
                            j += 2;
                            j = self.skip_ws(j);
                            if let Some((close_name, close_name_end)) = self.parse_tag_name(j) {
                                j = self.skip_ws(close_name_end);
                                if j < bytes.len() && bytes[j] == b'>' {
                                    if close_name == name {
                                        if nesting == 0 {
                                            // Found matching closing tag for this void element
                                            self.error(
                                                Span {
                                                    start: close_start,
                                                    end: j + 1,
                                                },
                                                "E-VOID_CHILDREN",
                                                format!(
                                                    "void element `<{name}>` cannot have children"
                                                ),
                                            );
                                            return Err(());
                                        }
                                    } else if is_void_element(&close_name) {
                                        // Closing tag for another void element - skip
                                    } else {
                                        // Closing tag for a non-void element - increase nesting
                                        nesting += 1;
                                    }
                                }
                            }
                            continue;
                        } else if bytes[j + 1].is_ascii_alphabetic() {
                            // Opening tag - increase nesting for non-void elements
                            let tag_start = j + 1;
                            if let Some((tag_name, tag_end)) = self.parse_tag_name(tag_start) {
                                if !is_void_element(&tag_name) && tag_name != name {
                                    nesting += 1;
                                }
                                j = tag_end;
                                continue;
                            }
                        }
                    }
                    j += 1;
                }
            }
            return Ok(Node::Element(element));
        }

        let mut element = Element {
            name,
            attrs,
            children: Vec::new(),
            self_closing: false,
            void: false,
            span: Span {
                start: span_start,
                end: open_end,
            },
        };
        let (children, close_end) = self.parse_children(&element.name, element.span)?;
        element.children = children;
        element.span.end = close_end;
        Ok(Node::Element(element))
    }

    /// Parses `Name` or `mod::Name` starting at `start`.
    fn parse_tag_name(&self, start: usize) -> Option<(String, usize)> {
        let source = self.source;
        let bytes = source.as_bytes();
        let mut i = start;
        let first = *bytes.get(i)?;
        if !first.is_ascii_alphabetic() {
            return None;
        }
        let mut name = String::new();
        let mut has_path = false;
        loop {
            let seg_start = i;
            let ch = source[i..].chars().next()?;
            if !(ch.is_alphabetic() || ch == '_') {
                return None;
            }
            i += ch.len_utf8();
            while i < bytes.len() {
                let ch = source[i..].chars().next()?;
                if ch.is_alphanumeric() || ch == '_' {
                    i += ch.len_utf8();
                } else {
                    break;
                }
            }
            name.push_str(&source[seg_start..i]);
            if i + 1 < bytes.len() && bytes[i] == b':' && bytes[i + 1] == b':' {
                has_path = true;
                name.push_str("::");
                i += 2;
                continue;
            }
            if i < bytes.len() && bytes[i] == b'.' {
                has_path = true;
                name.push('.');
                i += 1;
                continue;
            }
            break;
        }
        // Re-read native hyphenated names cleanly when there was no path.
        if !has_path {
            let mut j = start;
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-' || bytes[j] == b'_')
            {
                j += 1;
            }
            name = source[start..j].to_string();
            i = j;
        }
        Some((name, i))
    }

    /// Returns `Ok(true)` for components and `Ok(false)` for native elements.
    fn classify_tag(&mut self, name: &str, span: Span) -> Result<bool, ()> {
        if let Some(prefix) = name.strip_suffix(".Provider") {
            if !prefix.is_empty() && is_rust_path(prefix) {
                return Ok(true);
            }
            self.error(
                span,
                "E-INVALID-TAG",
                format!("`{name}` is not a valid context provider path"),
            );
            return Err(());
        }
        let last = name.rsplit("::").next().unwrap_or(name);
        let first = last.chars().next().unwrap_or('\0');
        if first.is_uppercase() {
            if !is_rust_path(name) {
                self.error(
                    span,
                    "E-INVALID_TAG",
                    format!("`{name}` is not a valid component path"),
                );
                return Err(());
            }
            return Ok(true);
        }
        if first.is_ascii_lowercase() {
            if name.contains("::") {
                self.error(
                    span,
                    "E-INVALID_TAG",
                    format!(
                        "`{name}` has a lowercase component name; custom components must start with an uppercase letter"
                    ),
                );
                return Err(());
            }
            if !name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
            {
                self.error(
                    span,
                    "E-INVALID_TAG",
                    format!("`{name}` is not a valid native element name"),
                );
                return Err(());
            }
            return Ok(false);
        }
        self.error(
            span,
            "E-INVALID_TAG",
            format!("`{name}` is not a valid tag name"),
        );
        Err(())
    }

    fn parse_attr(&mut self, start: usize, component: bool) -> Result<Attr, ()> {
        let source = self.source;
        let bytes = source.as_bytes();
        if bytes[start] == b'{' {
            let close = find_matching_brace(source, start, source.len()).ok_or_else(|| {
                self.error(
                    Span {
                        start,
                        end: (start + 1).min(source.len()),
                    },
                    "E-UNTERMINATED_SLOT",
                    "unterminated spread attribute `{...expr}`",
                );
            })?;
            let inner = &source[start + 1..close];
            let trimmed = inner.trim_start();
            if !trimmed.starts_with("...") {
                self.error(
                    Span {
                        start,
                        end: (start + 1).min(source.len()),
                    },
                    "E-SPREAD",
                    "expected `{...expr}` for prop spreading",
                );
                return Err(());
            }
            let leading = inner.len() - trimmed.len();
            let expr_start = start + 1 + leading + 3;
            let expr_end = close;
            let span = Span {
                start,
                end: close + 1,
            };
            if source[expr_start..expr_end].trim().is_empty() {
                self.error(
                    span,
                    "E-SPREAD",
                    "spread attribute requires an expression after `...`",
                );
                return Err(());
            }
            return Ok(Attr {
                name: String::new(),
                value: AttrValue::Spread {
                    expr_span: Span {
                        start: expr_start,
                        end: expr_end,
                    },
                },
                span,
            });
        }
        let first = source[start..].chars().next().unwrap_or('\0');
        if !(first.is_ascii_alphabetic() || first == '_') {
            self.error(
                Span {
                    start,
                    end: (start + 1).min(source.len()),
                },
                "E-INVALID_ATTR",
                "expected an attribute name",
            );
            return Err(());
        }
        let mut i = start;
        while i < bytes.len() {
            let ch = source[i..].chars().next().unwrap();
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == ':' {
                i += ch.len_utf8();
            } else {
                break;
            }
        }
        let name = source[start..i].to_string();
        let name_span = Span { start, end: i };

        if name.starts_with("if:") || name.starts_with("for:") {
            self.error(
                name_span,
                "E-UNSUPPORTED_DIRECTIVE",
                format!("directive `{name}` is not supported in v0.1.0"),
            );
            return Err(());
        }
        if i < bytes.len() && bytes[i] == b'.' {
            self.error(
                Span {
                    start: i,
                    end: i + 1,
                },
                "E-EVENT_MODIFIER",
                "event modifiers are not supported in v0.1.0",
            );
            return Err(());
        }
        if component && name.contains(['-', ':']) {
            self.error(
                name_span,
                "E-INVALID_PROP",
                format!("`{name}` is not a valid Rust prop field name"),
            );
            return Err(());
        }

        i = self.skip_ws(i);
        if i < bytes.len() && bytes[i] == b'=' {
            i = self.skip_ws(i + 1);
            if i >= bytes.len() {
                self.error(
                    Span { start, end: i },
                    "E-INVALID_ATTR",
                    format!("attribute `{name}` is missing a value"),
                );
                return Err(());
            }
            match bytes[i] {
                b'"' => {
                    let value_start = i + 1;
                    let mut end = value_start;
                    while end < bytes.len() {
                        if bytes[end] == b'\\' && end + 1 < bytes.len() {
                            end += 2; // skip escaped char (\" or \\)
                        } else if bytes[end] == b'"' {
                            break;
                        } else {
                            end += 1;
                        }
                    }
                    if end >= bytes.len() {
                        self.error(
                            Span {
                                start: value_start - 1,
                                end: bytes.len(),
                            },
                            "E-UNTERMINATED_ATTR",
                            format!("attribute `{name}` has an unterminated string value"),
                        );
                        return Err(());
                    }
                    let raw = &source[value_start..end];
                    let mut value = String::with_capacity(raw.len());
                    let mut chars = raw.chars().peekable();
                    while let Some(ch) = chars.next() {
                        if ch == '\\' {
                            match chars.next() {
                                Some('"') => value.push('"'),
                                Some('\\') => value.push('\\'),
                                Some(other) => {
                                    value.push('\\');
                                    value.push(other);
                                }
                                None => value.push('\\'),
                            }
                        } else {
                            value.push(ch);
                        }
                    }
                    let span = Span {
                        start,
                        end: end + 1,
                    };
                    self.validate_attr_value(
                        &name,
                        &AttrValue::Static {
                            value: value.clone(),
                        },
                        span,
                        component,
                    )?;
                    Ok(Attr {
                        name,
                        value: AttrValue::Static { value },
                        span,
                    })
                }
                b'{' => {
                    let close = find_matching_brace(source, i, source.len()).ok_or_else(|| {
                        self.error(
                            Span {
                                start: i,
                                end: i + 1,
                            },
                            "E-UNTERMINATED_SLOT",
                            format!("attribute `{name}` has an unterminated `{{...}}` expression"),
                        );
                    })?;
                    let expr_span = Span {
                        start: i + 1,
                        end: close,
                    };
                    let span = Span {
                        start,
                        end: close + 1,
                    };
                    Ok(Attr {
                        name,
                        value: AttrValue::Dynamic { expr_span },
                        span,
                    })
                }
                _ => {
                    self.error(
                        Span {
                            start: i,
                            end: i + 1,
                        },
                        "E-INVALID_ATTR",
                        format!(
                            "attribute `{name}` must use a quoted string or a `{{...}}` expression"
                        ),
                    );
                    Err(())
                }
            }
        } else {
            let span = Span { start, end: i };
            self.validate_attr_value(&name, &AttrValue::Empty, span, component)?;
            Ok(Attr {
                name,
                value: AttrValue::Empty,
                span,
            })
        }
    }

    fn validate_attr_value(
        &mut self,
        name: &str,
        value: &AttrValue,
        span: Span,
        component: bool,
    ) -> Result<(), ()> {
        if component {
            if matches!(value, AttrValue::Empty) {
                self.error(
                    span,
                    "E-PROP_VALUE_REQUIRED",
                    format!("prop `{name}` requires a value such as `{name}={{expr}}`"),
                );
                return Err(());
            }
            return Ok(());
        }
        if event_name(name).is_some() && !matches!(value, AttrValue::Dynamic { .. }) {
            self.error(
                span,
                "E-EVENT_VALUE",
                format!("event attribute `{name}` requires a closure in braces"),
            );
            return Err(());
        }
        if name == "key" {
            // `key` is an ordinary attribute in v0.1.0; no special semantics.
            return Ok(());
        }
        Ok(())
    }

    fn parse_children(
        &mut self,
        parent_name: &str,
        open_span: Span,
    ) -> Result<(Vec<Node>, usize), ()> {
        let source = self.source;
        let bytes = source.as_bytes();
        let mut children = Vec::new();
        let mut i = open_span.end.min(bytes.len());
        loop {
            if i >= bytes.len() {
                self.error(
                    open_span,
                    "E-UNTERMINATED_TAG",
                    format!("element <{parent_name}> is never closed"),
                );
                return Err(());
            }
            if bytes[i] == b'<' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                let close_start = i;
                let mut j = self.skip_ws(i + 2);
                let (name, name_end) = self.parse_tag_name(j).ok_or_else(|| {
                    self.error(
                        Span {
                            start: close_start,
                            end: (close_start + 2).min(source.len()),
                        },
                        "E-INVALID_TAG",
                        "expected a tag name in the closing tag",
                    );
                })?;
                j = self.skip_ws(name_end);
                if j >= bytes.len() || bytes[j] != b'>' {
                    self.error(
                        Span {
                            start: close_start,
                            end: j.min(source.len()),
                        },
                        "E-UNTERMINATED_TAG",
                        "closing tag is missing '>'",
                    );
                    return Err(());
                }
                let close_end = j + 1;
                if name != parent_name {
                    let code = if is_void_element(&name) && parent_name != name {
                        "E-VOID_CHILDREN"
                    } else {
                        "E-MISMATCHED_TAG"
                    };
                    self.error(
                        Span {
                            start: close_start,
                            end: close_end,
                        },
                        code,
                        if is_void_element(&name) {
                            format!("void element `<{name}>` cannot have children")
                        } else {
                            format!("expected `</{parent_name}>`, found `</{name}>`")
                        },
                    );
                    return Err(());
                }
                return Ok((children, close_end));
            }
            if bytes[i] == b'<' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_alphabetic() {
                let node = self.parse_element(i)?;
                i = node.span().end;
                children.push(node);
                continue;
            }
            if bytes[i] == b'{' {
                let close = find_matching_brace(source, i, source.len()).ok_or_else(|| {
                    self.error(
                        Span {
                            start: i,
                            end: i + 1,
                        },
                        "E-UNTERMINATED_SLOT",
                        "unterminated `{...}` expression slot",
                    );
                })?;
                let expr_span = Span {
                    start: i + 1,
                    end: close,
                };
                children.push(Node::Slot {
                    expr_span,
                    span: Span {
                        start: i,
                        end: close + 1,
                    },
                });
                i = close + 1;
                continue;
            }
            // Raw text until the next `<` (tag start or closing tag) or `{`.
            let text_start = i;
            while i < bytes.len() {
                if bytes[i] == b'{' {
                    break;
                }
                if bytes[i] == b'<' {
                    let is_tag = i + 1 < bytes.len()
                        && (bytes[i + 1].is_ascii_alphabetic()
                            || (bytes[i + 1] == b'/' && i + 2 < bytes.len()));
                    if is_tag {
                        break;
                    }
                }
                let ch = source[i..].chars().next().unwrap();
                i += ch.len_utf8();
            }
            let raw = &source[text_start..i];
            let text = normalize_text(raw);
            if !text.is_empty() {
                children.push(Node::Text {
                    text,
                    span: Span {
                        start: text_start,
                        end: i,
                    },
                });
            }
        }
    }
}

fn is_rust_path(path: &str) -> bool {
    path.split("::").all(|segment| {
        let mut chars = segment.chars();
        match chars.next() {
            Some(first) if first.is_alphabetic() || first == '_' => {
                chars.all(|c| c.is_alphanumeric() || c == '_')
            }
            _ => false,
        }
    })
}

fn props_type_for(component_path: &str) -> String {
    match component_path.rsplit_once("::") {
        Some((module, name)) => format!("{module}::{name}Props"),
        None => format!("{component_path}Props"),
    }
}
