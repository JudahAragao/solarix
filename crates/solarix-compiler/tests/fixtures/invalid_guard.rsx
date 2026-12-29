extern crate self as solarix_ssr;

pub struct TrustedHtml(String);
impl TrustedHtml {
    pub fn from_trusted_string(value: String) -> Self { TrustedHtml(value) }
    pub fn from_text(_: &str) -> Self { TrustedHtml(String::new()) }
}
pub struct Children;
impl Children { pub fn from_trusted_html(_: TrustedHtml) -> Self { Children } }
pub fn escape_text(_: &str) -> String { String::new() }
pub fn escape_attr(_: &str) -> String { String::new() }
pub fn push_separator(_: &mut String) {}
pub fn push_trusted_html(_: &mut String, _: TrustedHtml) {}
pub fn finish_html(html: String) -> String { html }
pub fn into_trusted_html<T>(_: T) -> TrustedHtml { TrustedHtml(String::new()) }
pub struct Route {
    pub path: &'static str,
    pub page: fn() -> TrustedHtml,
    pub scroll: bool,
    pub guard: Option<fn() -> Option<&'static str>>,
}
pub fn render_router(_: &[Route]) -> TrustedHtml { TrustedHtml(String::new()) }

fn bad_guard() -> bool { true }
fn Home() -> TrustedHtml { TrustedHtml::from_text("Home") }

pub fn App() -> String {
    <Router>
        <Route path="/" page={Home} guard={bad_guard} />
    </Router>
}
