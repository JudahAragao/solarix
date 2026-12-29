extern crate self as solarix_ssr;

pub struct TrustedHtml(String);
impl TrustedHtml { pub fn from_trusted_string(value: String) -> Self { Self(value) } }
pub struct Children;
impl From<Children> for TrustedHtml { fn from(_: Children) -> Self { Self(String::new()) } }
impl Children { pub fn from_trusted_html(_: String) -> Self { Self } }
pub fn push_trusted_html(_: &mut String, _: TrustedHtml) {}
pub fn finish_html(html: String) -> String { html }
pub fn escape_text(value: &str) -> String { value.to_owned() }
pub fn escape_attr(value: &str) -> String { value.to_owned() }

pub struct ChildProps {
    pub value: String,
}

pub fn Child(_: ChildProps) -> String { String::new() }

pub fn App() -> String {
    let value = String::from("moved");
    let rendered = <Child value={value} />;
    let _again = value;
    rendered
}
