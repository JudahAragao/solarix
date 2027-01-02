//! Native SSR helpers shared by compiler-generated Rust.
//!
//! The SSR layer stores already-rendered child output as owned strings. It is
//! not a virtual DOM and does not serialize arbitrary signals or props.

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;

pub const MARKER_PROTOCOL: &str = "solarix:v1";
pub const STATE_SCRIPT_ID: &str = "__SOLARIX_STATE__";
pub const STATE_PROTOCOL_VERSION: &str = MARKER_PROTOCOL;

pub fn escape_text(value: &str) -> String {
    escape(value, false)
}

pub fn escape_attr(value: &str) -> String {
    escape(value, true)
}

fn escape(value: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\'' if attribute => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub struct TrustedHtml(String);

impl TrustedHtml {
    /// Creates an explicitly trusted SSR fragment produced by Solarix's
    /// compiler or another reviewed renderer. Untrusted input must be escaped
    /// with [`escape_text`] or [`escape_attr`] before reaching this boundary.
    ///
    /// The generated SSR component return value (`String`) is the compiler's
    /// trusted output boundary; this constructor is the explicit hand-off for
    /// reviewed renderers that produce markup directly.
    pub fn from_trusted_string(html: String) -> Self {
        Self(html)
    }

    /// Creates trusted HTML from plain text, escaping markup characters.
    pub fn from_text(text: &str) -> Self {
        Self(escape_text(text))
    }

    /// Borrows the rendered HTML.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes the fragment and returns its rendered HTML.
    pub fn into_string(self) -> String {
        self.0
    }
}

/// Conversion used by generated SSR page wrappers and the SSR entry point.
///
/// A `String` returned by a generated SSR component is already-rendered
/// compiler output and is treated as trusted at this finalization boundary;
/// application values must be escaped before they enter component output.
pub trait IntoTrustedHtml {
    fn into_trusted_html(self) -> TrustedHtml;
}

impl IntoTrustedHtml for TrustedHtml {
    fn into_trusted_html(self) -> TrustedHtml {
        self
    }
}

impl IntoTrustedHtml for String {
    fn into_trusted_html(self) -> TrustedHtml {
        TrustedHtml::from_trusted_string(self)
    }
}

/// Converts a page output into [`TrustedHtml`].
pub fn into_trusted_html<O: IntoTrustedHtml>(value: O) -> TrustedHtml {
    value.into_trusted_html()
}

/// Conversion used by generated SSR fragments so one `.rsx` source can target
/// components returning either `String` or [`TrustedHtml`].
pub trait FromSolarixHtml {
    fn from_solarix_html(html: String) -> Self;
}

impl FromSolarixHtml for String {
    fn from_solarix_html(html: String) -> Self {
        html
    }
}

impl FromSolarixHtml for TrustedHtml {
    fn from_solarix_html(html: String) -> Self {
        TrustedHtml::from_trusted_string(html)
    }
}

/// Finishes a generated SSR fragment, inferring `String` or `TrustedHtml` from
/// the component return type.
pub fn finish_html<O: FromSolarixHtml>(html: String) -> O {
    O::from_solarix_html(html)
}

/// Converts a page output into the final HTML string.
pub fn into_html<O: IntoTrustedHtml>(value: O) -> String {
    value.into_trusted_html().into_string()
}

pub mod router;

pub use router::{
    ROUTER_REDIRECT_LIMIT, Route, current_router_path, match_route, match_routes, parse_query,
    render_router, render_router_for_path, set_router_path, split_path_query, with_router_path,
};

enum ChildrenPayload {
    Rendered(Option<TrustedHtml>),
    Deferred(Option<Box<dyn FnOnce() -> String>>),
}

pub struct Children {
    payload: ChildrenPayload,
}

impl Children {
    pub fn from_trusted_html(html: String) -> Self {
        Self {
            payload: ChildrenPayload::Rendered(Some(TrustedHtml::from_trusted_string(html))),
        }
    }

    /// Creates a one-shot child payload rendered when the parent consumes it.
    /// This lets provider children render while the context value is active.
    pub fn deferred<F>(render: F) -> Self
    where
        F: FnOnce() -> String + 'static,
    {
        Self {
            payload: ChildrenPayload::Deferred(Some(Box::new(render))),
        }
    }

    fn take_html(self) -> TrustedHtml {
        match self.payload {
            ChildrenPayload::Rendered(Some(html)) => html,
            ChildrenPayload::Rendered(None) | ChildrenPayload::Deferred(None) => {
                panic!("Solarix SSR Children was consumed more than once")
            }
            ChildrenPayload::Deferred(Some(render)) => {
                let html = render();
                TrustedHtml::from_trusted_string(html)
            }
        }
    }
}

pub fn push_trusted_html(output: &mut String, value: TrustedHtml) {
    output.push_str(&value.0);
}

impl From<Children> for TrustedHtml {
    fn from(value: Children) -> Self {
        value.take_html()
    }
}

pub fn push_children(output: &mut String, children: Children) {
    push_trusted_html(output, children.into());
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateError {
    DuplicateKey(String),
    Serialization(String),
}

impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateKey(key) => write!(f, "duplicate Solarix state key `{key}`"),
            Self::Serialization(message) => {
                write!(f, "Solarix state serialization failed: {message}")
            }
        }
    }
}

impl std::error::Error for StateError {}

#[derive(Default)]
pub struct StateCollector {
    values: BTreeMap<String, serde_json::Value>,
}

impl StateCollector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register<T: Serialize>(
        &mut self,
        key: impl Into<String>,
        value: T,
    ) -> Result<(), StateError> {
        let key = key.into();
        if self.values.contains_key(&key) {
            return Err(StateError::DuplicateKey(key));
        }
        let value = serde_json::to_value(value)
            .map_err(|error| StateError::Serialization(error.to_string()))?;
        self.values.insert(key, value);
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn payload(&self) -> Result<String, StateError> {
        let envelope = serde_json::json!({
            "version": STATE_PROTOCOL_VERSION,
            "values": &self.values,
        });
        let json = serde_json::to_string(&envelope)
            .map_err(|error| StateError::Serialization(error.to_string()))?;
        Ok(safe_script_json(&json))
    }

    pub fn script_tag(&self) -> Result<String, StateError> {
        Ok(format!(
            "<script id=\"{STATE_SCRIPT_ID}\" type=\"application/json\">{}</script>",
            self.payload()?
        ))
    }
}

fn safe_script_json(json: &str) -> String {
    json.replace('&', "\\u0026")
        .replace('<', "\\u003C")
        .replace('>', "\\u003E")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

pub fn text_marker(id: usize) -> String {
    format!("<!--{MARKER_PROTOCOL}:t{id}-->")
}

pub fn range_start_marker(id: usize) -> String {
    format!("<!--{MARKER_PROTOCOL}:rs{id}-->")
}

pub fn range_end_marker(id: usize) -> String {
    format!("<!--{MARKER_PROTOCOL}:re{id}-->")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Serializer;
    use serde::ser::Error as _;

    #[test]
    fn escaping_is_context_specific() {
        assert_eq!(escape_text("<&>"), "&lt;&amp;&gt;");
        assert_eq!(escape_attr("<&>\"'"), "&lt;&amp;&gt;&quot;&#39;");
    }

    #[test]
    fn state_is_explicit_stable_and_script_safe() {
        let mut state = StateCollector::new();
        state
            .register("user", "</script><script>alert(1)</script>")
            .unwrap();
        let payload = state.payload().unwrap();
        assert!(!payload.contains("</script"));
        assert!(payload.contains("\\u003C/script"));
        assert!(payload.contains("\"version\":\"solarix:v1\""));
        assert!(payload.contains("\"values\""));
        assert!(state.script_tag().unwrap().contains(STATE_SCRIPT_ID));
        assert_eq!(
            state.register("user", 2).unwrap_err(),
            StateError::DuplicateKey("user".to_owned())
        );
    }

    #[test]
    fn children_are_one_shot() {
        let children = Children::from_trusted_html("<b>x</b>".to_owned());
        let mut output = String::new();
        push_children(&mut output, children);
        assert_eq!(output, "<b>x</b>");
    }

    #[test]
    fn state_serialization_failure_is_explicit() {
        struct Unsupported;
        impl Serialize for Unsupported {
            fn serialize<S>(&self, _serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                Err(S::Error::custom("unsupported state"))
            }
        }

        let mut state = StateCollector::new();
        let error = state.register("unsupported", Unsupported).unwrap_err();
        assert!(
            matches!(error, StateError::Serialization(message) if message.contains("unsupported state"))
        );
    }

    #[test]
    fn ssr_render_helpers_are_deterministic_across_runs() {
        fn render() -> String {
            format!(
                "<main>{}{}{}",
                text_marker(0),
                escape_text("stable"),
                range_end_marker(1)
            )
        }
        assert_eq!(render(), render());
    }
}
