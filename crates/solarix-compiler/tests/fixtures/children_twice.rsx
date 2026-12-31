extern crate self as solarix_ssr;

pub struct Children;
impl Children { pub fn from_trusted_html(_: String) -> Self { Self } }
pub struct TrustedHtml(String);
impl TrustedHtml { pub fn from_trusted_string(value: String) -> Self { Self(value) } }
impl From<Children> for TrustedHtml { fn from(_: Children) -> Self { Self(String::new()) } }
pub fn push_trusted_html(_: &mut String, _: TrustedHtml) {}
pub fn finish_html(html: String) -> String { html }
pub fn escape_text(value: &str) -> String { value.to_owned() }
pub fn escape_attr(value: &str) -> String { value.to_owned() }

pub struct ChildProps {
    pub children: Children,
}

pub fn Child(props: ChildProps) -> String {
    <div>{props.children}{props.children}</div>
}

pub fn App() -> String {
    <Child><span>one shot</span></Child>
}
