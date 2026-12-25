//! Rust-aware lexical scanning helpers.
//!
//! The compiler is not a Rust parser. It only needs to skip literals and
//! comments correctly so delimiters inside them stay inert.

/// Returns the end offset (exclusive) of a Rust string, byte string, C string,
/// raw string, or character literal starting at `start`, if one starts there.
pub(crate) fn literal_end(source: &str, start: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    if start >= len {
        return None;
    }
    match bytes[start] {
        b'"' => Some(scan_quoted(source, start + 1, b'"').unwrap_or(len)),
        b'\'' => scan_char(source, start),
        b'b' | b'c' if start + 1 < len && bytes[start + 1] == b'"' => {
            Some(scan_quoted(source, start + 2, b'"').unwrap_or(len))
        }
        b'b' | b'c' if start + 1 < len && bytes[start + 1] == b'\'' => scan_char(source, start + 1),
        b'r' if start + 1 < len && (bytes[start + 1] == b'"' || bytes[start + 1] == b'#') => {
            scan_raw_string(source, start + 1).or(Some(len))
        }
        b'b' | b'c'
            if start + 2 < len
                && bytes[start + 1] == b'r'
                && (bytes[start + 2] == b'"' || bytes[start + 2] == b'#') =>
        {
            scan_raw_string(source, start + 2).or(Some(len))
        }
        _ => None,
    }
}

fn scan_quoted(source: &str, mut i: usize, quote: u8) -> Option<usize> {
    let bytes = source.as_bytes();
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b if b == quote => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn scan_raw_string(source: &str, mut i: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut hashes = 0usize;
    while i < bytes.len() && bytes[i] == b'#' {
        hashes += 1;
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'"' {
        return None;
    }
    i += 1;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let mut matched = 0usize;
            while matched < hashes
                && i + 1 + matched < bytes.len()
                && bytes[i + 1 + matched] == b'#'
            {
                matched += 1;
            }
            if matched == hashes {
                return Some(i + 1 + hashes);
            }
        }
        i += 1;
    }
    None
}

fn scan_char(source: &str, quote: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut i = quote + 1;
    if i >= bytes.len() {
        return None;
    }
    if bytes[i] == b'\\' {
        i += 2;
        if i < bytes.len() && bytes[i - 1] == b'u' && bytes[i] == b'{' {
            while i < bytes.len() && bytes[i] != b'}' {
                i += 1;
            }
            i += 1;
        }
    } else {
        let ch = source[i..].chars().next()?;
        if ch == '\'' || ch == '\n' {
            return None;
        }
        i += ch.len_utf8();
    }
    if i < bytes.len() && bytes[i] == b'\'' {
        Some(i + 1)
    } else {
        None
    }
}

/// Returns the end offset (exclusive) of a line comment starting at `start`.
pub(crate) fn line_comment_end(source: &str, start: usize) -> usize {
    match source[start..].find('\n') {
        Some(offset) => start + offset,
        None => source.len(),
    }
}

/// Returns the end offset (exclusive) of a nested block comment starting at
/// `start`, or `None` when it is unterminated.
pub(crate) fn block_comment_end(source: &str, start: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut i = start;
    while i + 1 < bytes.len() {
        if bytes[i] == b'/' && bytes[i + 1] == b'*' {
            depth += 1;
            i += 2;
        } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return Some(i);
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Finds the matching `}` for the `{` at `open`, respecting nested delimiters,
/// strings, character literals, comments, and raw strings.
pub(crate) fn find_matching_brace(source: &str, open: usize, limit: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let limit = limit.min(bytes.len());
    if open >= limit || bytes[open] != b'{' {
        return None;
    }
    let mut depth = 1usize;
    let mut i = open + 1;
    while i < limit {
        if bytes[i] == b'/' && i + 1 < limit && bytes[i + 1] == b'/' {
            i = line_comment_end(source, i).min(limit);
            continue;
        }
        if bytes[i] == b'/' && i + 1 < limit && bytes[i + 1] == b'*' {
            i = block_comment_end(source, i)?;
            continue;
        }
        if let Some(end) = literal_end(source, i) {
            i = end;
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Deterministic whitespace normalization for markup text children.
///
/// Runs containing a newline collapse to one space. Leading/trailing
/// whitespace that contains a newline is removed. Whitespace-only text becomes
/// empty and is dropped.
pub(crate) fn normalize_text(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let leading: String = raw.chars().take_while(|c| c.is_whitespace()).collect();
    let trailing: String = raw
        .chars()
        .rev()
        .take_while(|c| c.is_whitespace())
        .collect();
    let strip_start = leading.contains('\n') || leading.contains('\r');
    let strip_end = trailing.contains('\n') || trailing.contains('\r');

    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            let mut run = String::new();
            run.push(c);
            while let Some(&next) = chars.peek() {
                if next.is_whitespace() {
                    run.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            if run.contains('\n') || run.contains('\r') {
                out.push(' ');
            } else {
                out.push_str(&run);
            }
        } else {
            out.push(c);
        }
    }
    if strip_start {
        out = out.trim_start().to_string();
    }
    if strip_end {
        out = out.trim_end().to_string();
    }
    if out.chars().all(char::is_whitespace) {
        String::new()
    } else {
        out
    }
}

pub(crate) fn escape_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn escape_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn rust_string_literal(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn is_void_element(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

pub(crate) fn is_boolean_attribute(name: &str) -> bool {
    matches!(
        name,
        "allowfullscreen"
            | "async"
            | "autofocus"
            | "autoplay"
            | "checked"
            | "controls"
            | "default"
            | "defer"
            | "disabled"
            | "formnovalidate"
            | "hidden"
            | "inert"
            | "ismap"
            | "itemscope"
            | "loop"
            | "multiple"
            | "muted"
            | "nomodule"
            | "novalidate"
            | "open"
            | "playsinline"
            | "readOnly"
            | "readonly"
            | "required"
            | "reversed"
            | "selected"
    )
}

/// Returns the DOM event name for a native event attribute such as `onClick`,
/// or `None` when the attribute is not an event attribute.
pub(crate) fn event_name(attr_name: &str) -> Option<String> {
    let suffix = attr_name.strip_prefix("on")?;
    let first = suffix.chars().next()?;
    if !first.is_ascii_uppercase() {
        return None;
    }
    Some(suffix.to_ascii_lowercase())
}
