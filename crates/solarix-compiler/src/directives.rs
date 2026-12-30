//! `css!` directive recognition and top-level module declaration reporting.
//!
//! The compiler is not a Rust parser. It only needs to find
//! top-level `css!("...");` directives and `mod name;` declarations
//! outside of strings, comments, char literals, and macro bodies.

use crate::lex::{block_comment_end, line_comment_end, literal_end};
use crate::{Diagnostic, Span, StyleEntry};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct CssDirective {
    pub span: Span,
    pub literal: String,
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone)]
pub struct ModuleDecl {
    pub span: Span,
    pub name: String,
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Default)]
pub struct TopLevelScanResult {
    pub css_directives: Vec<CssDirective>,
    pub module_decls: Vec<ModuleDecl>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Scans `source` for top-level `css!("path")` directives and `mod name;`
/// declarations. Does not descend into function bodies, only tracks brace
/// depth at top level.
pub(crate) fn scan_top_level(source: &str, file: &str, base: Option<&Path>) -> TopLevelScanResult {
    let mut result = TopLevelScanResult::default();
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut brace_depth = 0usize; // depth of `{` at top level
    let mut in_macro = false; // inside macro_rules! { ... } or macro body

    while i < len {
        // Skip whitespace
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }

        // Handle string/char/raw literals
        if let Some(end) = literal_end(source, i) {
            i = end;
            continue;
        }

        // Line comment
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i = line_comment_end(source, i);
            continue;
        }

        // Block comment
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            if let Some(end) = block_comment_end(source, i) {
                i = end;
            } else {
                i = len;
            }
            continue;
        }

        // Track brace depth for top-level context
        if bytes[i] == b'{' {
            brace_depth += 1;
            i += 1;
            continue;
        }
        if bytes[i] == b'}' {
            if brace_depth > 0 {
                brace_depth -= 1;
            }
            i += 1;
            continue;
        }

        // Track macro bodies (macro_rules! { ... })
        if !in_macro && i + 13 <= len && &source[i..i + 13] == "macro_rules!" {
            // Find the opening brace of the macro
            let mut j = i + 13;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < len && bytes[j] == b'!' {
                j += 1;
                while j < len && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < len && bytes[j] == b'{' {
                    in_macro = true;
                    brace_depth = 1;
                    i = j + 1;
                    continue;
                }
            }
        }

        if in_macro {
            // We only care about exiting the macro's top brace
            if bytes[i] == b'{' {
                brace_depth += 1;
            } else if bytes[i] == b'}' {
                brace_depth -= 1;
                if brace_depth == 0 {
                    in_macro = false;
                }
            }
            i += 1;
            continue;
        }

        // At top level (brace_depth == 0): check for css! directive
        if brace_depth == 0 && i + 4 <= len && &source[i..i + 4] == "css!" {
            // Must be whole word: preceded by whitespace/punct, followed by (
            let prev_ok = i == 0 || !source[i - 1..i].chars().next().unwrap().is_alphanumeric();
            let next_ok = i + 4 < len && bytes[i + 4] == b'(';
            if prev_ok && next_ok {
                if let Some(dir) = parse_css_directive(source, file, i, base) {
                    let (line, column) = line_column(source, dir.span.start);
                    let end = dir.span.end;
                    let mut entry = dir;
                    entry.line = line;
                    entry.column = column;
                    result.css_directives.push(entry);
                    // Skip past the directive
                    i = end;
                    continue;
                } else {
                    // Invalid syntax at top level
                    // Find the end of this css! construct to report span
                    let mut j = i + 4; // skip "css!"
                    while j < len && source.as_bytes()[j] != b';' && source.as_bytes()[j] != b'\n' {
                        j += 1;
                    }
                    if j < len && source.as_bytes()[j] == b';' {
                        j += 1;
                    }
                    let span = Span { start: i, end: j };
                    result.diagnostics.push(Diagnostic::at(
                        file,
                        source,
                        span,
                        "E-CSS-SYNTAX",
                        "invalid css! directive: expected css!(\"path.css\");",
                    ));
                    i = j;
                    continue;
                }
            }
        } else if brace_depth > 0 && i + 4 <= len && &source[i..i + 4] == "css!" {
            // css! inside a block (function body, etc.) - not allowed
            let prev_ok = i == 0 || !source[i - 1..i].chars().next().unwrap().is_alphanumeric();
            let next_ok = i + 4 < len && bytes[i + 4] == b'(';
            if prev_ok && next_ok {
                let mut j = i + 4;
                while j < len && source.as_bytes()[j] != b';' && source.as_bytes()[j] != b'\n' {
                    j += 1;
                }
                if j < len && source.as_bytes()[j] == b';' {
                    j += 1;
                }
                let span = Span { start: i, end: j };
                result.diagnostics.push(Diagnostic::at(
                    file,
                    source,
                    span,
                    "E-CSS-POSITION",
                    "css! directive is only allowed at top level",
                ));
                i = j;
                continue;
            }
        }

        // At top level: check for `mod name;` declaration
        if brace_depth == 0 && i + 3 <= len && &source[i..i + 3] == "mod" {
            // Check if there's a #[path = ...] attribute immediately before
            if has_path_attribute_before(source, i) {
                // Skip past this mod declaration manually
                i = skip_mod_declaration(source, i);
                continue;
            }
            if let Some(decl) = parse_module_decl(source, file, i) {
                let (line, column) = line_column(source, decl.span.start);
                let end = decl.span.end;
                let mut entry = decl;
                entry.line = line;
                entry.column = column;
                result.module_decls.push(entry);
                i = end;
                continue;
            }
        }

        i += 1;
    }

    result
}

/// Parses a `css!("literal");` directive starting at `start` (the `c` of `css!`).
/// Returns `None` if syntax is invalid (diagnostics are added to result elsewhere).
fn parse_css_directive(
    source: &str,
    _file: &str,
    start: usize,
    _base: Option<&Path>,
) -> Option<CssDirective> {
    // Find opening paren after css!
    let mut i = start + 4; // skip "css!"
    if i >= source.len() || source.as_bytes()[i] != b'(' {
        return None;
    }
    i += 1; // skip '('

    // Skip whitespace
    while i < source.len() && source.as_bytes()[i].is_ascii_whitespace() {
        i += 1;
    }

    // Expect string literal
    let literal_start = i;
    let literal_end_offset = literal_end(source, i)?;
    let literal = &source[literal_start..literal_end_offset];
    // literal includes the quotes; extract inner
    if literal.len() < 2
        || !matches!(
            (literal.as_bytes()[0], literal.as_bytes()[literal.len() - 1]),
            (b'"', b'"')
        )
    {
        return None;
    }
    let inner = literal[1..literal.len() - 1].to_owned();

    i = literal_end_offset;

    // Skip whitespace
    while i < source.len() && source.as_bytes()[i].is_ascii_whitespace() {
        i += 1;
    }

    // Expect ')'
    if i >= source.len() || source.as_bytes()[i] != b')' {
        return None;
    }
    i += 1;

    // Skip whitespace
    while i < source.len() && source.as_bytes()[i].is_ascii_whitespace() {
        i += 1;
    }

    // Expect ';'
    if i >= source.len() || source.as_bytes()[i] != b';' {
        return None;
    }
    i += 1; // include semicolon in span

    Some(CssDirective {
        span: Span { start, end: i },
        literal: inner,
        line: 0,
        column: 0,
    })
}

/// Parses a `mod name;` or `pub mod name;` declaration at top level.
/// Does NOT record inline modules (`mod name { ... }`) or attributed modules
/// (`#[path = "..."] mod name;`).
fn parse_module_decl(source: &str, _file: &str, start: usize) -> Option<ModuleDecl> {
    let mut i = start;

    // Skip `mod` keyword (we know it's there)
    i += 3;

    // Skip whitespace
    while i < source.len() && source.as_bytes()[i].is_ascii_whitespace() {
        i += 1;
    }

    // Check for `pub` prefix
    if i + 3 <= source.len() && &source[i..i + 3] == "pub" {
        // Must be followed by whitespace
        if i + 3 < source.len() && source.as_bytes()[i + 3].is_ascii_whitespace() {
            i += 3;
            while i < source.len() && source.as_bytes()[i].is_ascii_whitespace() {
                i += 1;
            }
        }
    }

    // Must have identifier
    if i >= source.len() || !is_ident_start(source.as_bytes()[i]) {
        return None;
    }

    let name_start = i;
    i += 1;
    while i < source.len() && is_ident_continue(source.as_bytes()[i]) {
        i += 1;
    }
    let name = source[name_start..i].to_owned();

    // Skip whitespace
    while i < source.len() && source.as_bytes()[i].is_ascii_whitespace() {
        i += 1;
    }

    // Check for inline module `{` or attributed module
    if i < source.len() {
        let b = source.as_bytes()[i];
        if b == b'{' {
            // Inline module - don't record
            return None;
        }
        if b == b'#' {
            // Attribute - check if it's `#[path = ...]`
            let mut j = i + 1;
            while j < source.len() && source.as_bytes()[j].is_ascii_whitespace() {
                j += 1;
            }
            if j + 5 <= source.len() && &source[j..j + 5] == "path" {
                // #[path ...] mod - don't record
                return None;
            }
        }
        if b == b';' {
            // Valid top-level mod declaration
            let end = i + 1; // include semicolon
            return Some(ModuleDecl {
                span: Span { start, end },
                name,
                line: 0,
                column: 0,
            });
        }
    }

    None
}

fn is_ident_start(b: u8) -> bool {
    matches!(b, b'a'..=b'z' | b'A'..=b'Z' | b'_')
}

fn is_ident_continue(b: u8) -> bool {
    matches!(b, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_')
}

/// Line/column from offset (duplicated from lib.rs to avoid circular dep)
fn line_column(source: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(source.len());
    let prefix = &source[..offset];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let column = prefix
        .rsplit_once('\n')
        .map(|(_, rest)| rest.chars().count())
        .unwrap_or_else(|| prefix.chars().count())
        + 1;
    (line, column)
}

/// Checks if there's a `#[path = ...]` attribute immediately before `mod` at `mod_start`.
fn has_path_attribute_before(source: &str, mod_start: usize) -> bool {
    let mut i = mod_start;
    // Skip backwards over whitespace
    while i > 0 && source.as_bytes()[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    // Check for closing `]` at position i-1
    if i == 0 || source.as_bytes()[i - 1] != b']' {
        return false;
    }
    // Find the matching `[` for the attribute (track `[` and `]` pairs)
    let mut j = i - 1;
    let mut bracket_depth = 0;
    while j >= 1 {
        if source.as_bytes()[j] == b']' {
            bracket_depth += 1;
        } else if source.as_bytes()[j] == b'[' {
            if bracket_depth == 1 {
                // This `[` matches the closing `]` we started from
                // Check if this `[` is part of `#[`
                if j >= 1 && source.as_bytes()[j - 1] == b'#' {
                    // Check if it's a path attribute
                    let attr_content = &source[j + 1..i - 1];
                    return attr_content.contains("path");
                }
            }
            bracket_depth -= 1;
        }
        j -= 1;
    }
    false
}

/// Skips a `mod name;` declaration starting at `mod_start`, returns position after semicolon.
fn skip_mod_declaration(source: &str, mod_start: usize) -> usize {
    let mut i = mod_start + 3; // skip "mod"
    // Skip whitespace
    while i < source.len() && source.as_bytes()[i].is_ascii_whitespace() {
        i += 1;
    }
    // Skip optional `pub`
    if i + 3 <= source.len() && &source[i..i + 3] == "pub" {
        if i + 3 < source.len() && source.as_bytes()[i + 3].is_ascii_whitespace() {
            i += 3;
            while i < source.len() && source.as_bytes()[i].is_ascii_whitespace() {
                i += 1;
            }
        }
    }
    // Skip identifier
    while i < source.len() && is_ident_continue(source.as_bytes()[i]) {
        i += 1;
    }
    // Skip whitespace
    while i < source.len() && source.as_bytes()[i].is_ascii_whitespace() {
        i += 1;
    }
    // Skip until semicolon
    while i < source.len() && source.as_bytes()[i] != b';' {
        i += 1;
    }
    if i < source.len() && source.as_bytes()[i] == b';' {
        i += 1;
    }
    i
}

/// Replaces the first `css!` directive with the `pub static __SOLARIX_CSS`
/// constant containing all styles, and removes subsequent `css!` directives.
pub(crate) fn rewrite_css_directives(
    source: &str,
    file: &str,
    base: Option<&Path>,
    styles: &[StyleEntry], // (key, content) already resolved
) -> Result<String, Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
    let scan = scan_top_level(source, file, base);

    // Validate all css! directives first
    for dir in &scan.css_directives {
        // Check base path
        if base.is_none() {
            diagnostics.push(Diagnostic::at(
                file,
                source,
                dir.span,
                "E-CSS-BASE",
                "css! requires a base path for file resolution; use compile_artifact_at",
            ));
        }

        // Check path escape
        if dir.literal.starts_with("..")
            || dir.literal.starts_with('/')
            || dir.literal.contains("\\")
        {
            diagnostics.push(Diagnostic::at(
                file,
                source,
                dir.span,
                "E-CSS-PATH",
                format!(
                    "css! path must be relative and within project: {}",
                    dir.literal
                ),
            ));
        }
    }

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    // Build the replacement constant
    let entries: Vec<String> = styles
        .iter()
        .map(|entry| {
            format!(
                "    (\"{}\", {}),",
                entry.key,
                escape_rust_string(&entry.content)
            )
        })
        .collect();

    let const_code = if entries.is_empty() {
        String::new()
    } else {
        format!(
            "#[allow(dead_code)]\npub static __SOLARIX_CSS: &[(&str, &str)] = &[\n{}\n];\n\n",
            entries.join("\n")
        )
    };

    // Now do the actual rewrite: replace first css! with const, remove others
    let mut output = String::with_capacity(source.len() + const_code.len());
    let mut last = 0usize;
    let mut first = true;

    for dir in &scan.css_directives {
        output.push_str(&source[last..dir.span.start]);
        if first {
            output.push_str(&const_code);
            first = false;
        }
        // Subsequent css! become empty
        last = dir.span.end;
    }
    output.push_str(&source[last..]);

    Ok(output)
}

/// Version that accepts a pre-computed scan result to avoid re-scanning.
pub(crate) fn rewrite_css_directives_with_scan(
    source: &str,
    _file: &str,
    _base: Option<&Path>,
    styles: &[StyleEntry],
    scan: &TopLevelScanResult,
) -> Result<String, Vec<Diagnostic>> {
    // Diagnostics already validated in compile_artifact_at, but keep for safety
    if !scan.diagnostics.is_empty() {
        return Err(scan.diagnostics.clone());
    }

    // Build the replacement constant
    let entries: Vec<String> = styles
        .iter()
        .map(|entry| {
            format!(
                "    (\"{}\", {}),",
                entry.key,
                escape_rust_string(&entry.content)
            )
        })
        .collect();

    let const_code = if entries.is_empty() {
        String::new()
    } else {
        format!(
            "#[allow(dead_code)]\npub static __SOLARIX_CSS: &[(&str, &str)] = &[\n{}\n];\n\n",
            entries.join("\n")
        )
    };

    // Now do the actual rewrite: replace first css! with const, remove others
    let mut output = String::with_capacity(source.len() + const_code.len());
    let mut last = 0usize;
    let mut first = true;

    for dir in &scan.css_directives {
        output.push_str(&source[last..dir.span.start]);
        if first {
            output.push_str(&const_code);
            first = false;
        }
        // Subsequent css! become empty
        last = dir.span.end;
    }
    output.push_str(&source[last..]);

    Ok(output)
}

fn escape_rust_string(s: &str) -> String {
    // Produce a Rust string literal with proper escaping
    let mut out = String::with_capacity(s.len() + 4);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => {
                out.push_str(&format!("\\u{{{:04x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn scan_finds_css_directive() {
        let source = r#"css!("menu.css");
pub fn App() -> DomNode { <div></div> }
"#;
        let result = scan_top_level(source, "src/app.rsx", Some(PathBuf::from(".").as_path()));
        assert_eq!(result.css_directives.len(), 1);
        assert_eq!(result.css_directives[0].literal, "menu.css");
    }

    #[test]
    fn scan_ignores_css_in_string_and_comment() {
        let source = r#"// css!("a.css");
let s = "css!(\"b.css\")";
"#;
        let result = scan_top_level(source, "src/app.rsx", None);
        assert!(result.css_directives.is_empty());
    }

    #[test]
    fn scan_finds_mod_decl() {
        let source = r#"mod menu;
pub mod ui;
"#;
        let result = scan_top_level(source, "src/app.rsx", None);
        assert_eq!(result.module_decls.len(), 2);
        assert_eq!(result.module_decls[0].name, "menu");
        assert_eq!(result.module_decls[1].name, "ui");
    }

    #[test]
    fn scan_ignores_inline_mod() {
        let source = r#"mod menu { pub fn x() {} }
"#;
        let result = scan_top_level(source, "src/app.rsx", None);
        assert!(result.module_decls.is_empty());
    }

    #[test]
    fn scan_ignores_attributed_mod() {
        let source = r#"#[path = "other.rs"] mod menu;
"#;
        let result = scan_top_level(source, "src/app.rsx", None);
        assert!(result.module_decls.is_empty());
    }

    #[test]
    fn rewrite_replaces_first_removes_rest() {
        let source = r#"css!("a.css");
css!("b.css");
"#;
        let styles = vec![
            StyleEntry {
                key: "src/a.css".to_owned(),
                content: ".a{}".to_owned(),
                line: 1,
                column: 1,
            },
            StyleEntry {
                key: "src/b.css".to_owned(),
                content: ".b{}".to_owned(),
                line: 2,
                column: 1,
            },
        ];
        let scan = scan_top_level(source, "src/app.rsx", Some(PathBuf::from(".").as_path()));
        let out = rewrite_css_directives_with_scan(
            source,
            "src/app.rsx",
            Some(PathBuf::from(".").as_path()),
            &styles,
            &scan,
        )
        .unwrap();
        assert!(out.contains("pub static __SOLARIX_CSS"));
        assert!(out.contains(r#"("src/a.css", ".a{}")"#));
        assert!(out.contains(r#"("src/b.css", ".b{}")"#));
        assert_eq!(out.matches("css!").count(), 0);
    }

    #[test]
    fn rewrite_without_base_returns_source_without_css_directive() {
        // Without base, rewrite removes css! directives (validation happens in compile_artifact_at)
        // If no styles provided, no constant is generated
        let source = r#"css!("a.css");
"#;
        let scan = scan_top_level(source, "src/app.rsx", None);
        let out =
            rewrite_css_directives_with_scan(source, "src/app.rsx", None, &[], &scan).unwrap();
        assert!(!out.contains("css!"));
        assert!(!out.contains("pub static __SOLARIX_CSS"));
    }

    #[test]
    fn rewrite_with_escape_passes_validation_in_compile() {
        // Path escape is validated in compile_artifact_at, not here
        let source = r#"css!("../bad.css");
"#;
        let scan = scan_top_level(source, "src/app.rsx", Some(PathBuf::from(".").as_path()));
        let out = rewrite_css_directives_with_scan(
            source,
            "src/app.rsx",
            Some(PathBuf::from(".").as_path()),
            &[],
            &scan,
        )
        .unwrap();
        assert!(!out.contains("css!"));
    }
}
