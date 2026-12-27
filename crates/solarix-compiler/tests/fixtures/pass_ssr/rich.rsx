extern crate self as solarix_ssr;

pub struct TrustedHtml(String);
impl TrustedHtml { pub fn from_trusted_string(value: String) -> Self { Self(value) } }
pub struct Children;
impl Children { pub fn from_trusted_html(_: String) -> Self { Self } }
impl From<Children> for TrustedHtml { fn from(_: Children) -> Self { Self(String::new()) } }
pub fn push_trusted_html(_: &mut String, _: TrustedHtml) {}
pub fn escape_text(value: &str) -> String { value.to_owned() }
pub fn escape_attr(value: &str) -> String { value.to_owned() }

pub struct CardProps { pub children: Children }
pub fn Card(_: CardProps) -> String { String::new() }

pub fn App() -> String {
    <main>
        <Card><p>{1}</p></Card>
        {if true { <ul>{[1, 2].into_iter().map(|value| <li>{value}</li>)}</ul> } else { <p>empty</p> }}
    </main>
}
