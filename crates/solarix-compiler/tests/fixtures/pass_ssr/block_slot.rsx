extern crate self as solarix_ssr;

pub struct TrustedHtml(String);
impl TrustedHtml { pub fn from_trusted_string(value: String) -> Self { Self(value) } }
pub fn push_trusted_html(_: &mut String, _: TrustedHtml) {}
pub fn escape_text(value: &str) -> String { value.to_owned() }
pub fn escape_attr(value: &str) -> String { value.to_owned() }

pub fn App() -> String {
    <section>{let value = 1; <p>{value}</p>}</section>
}
