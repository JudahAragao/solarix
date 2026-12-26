use axum::{Router, response::Html, routing::get};

pub fn render_page() -> String {
    solarix_example_ui::Page()
}

pub async fn page() -> Html<String> {
    Html(render_page())
}

pub fn router() -> Router {
    Router::new().route("/", get(page))
}

#[cfg(test)]
mod tests {
    use super::render_page;

    #[test]
    fn server_html_contains_component_and_range_boundaries() {
        let html = render_page();
        assert!(html.contains("<!--solarix:v1:rs1--><section class=\"shell\">"));
        assert!(html.contains("<section class=\"shell\"><!--solarix:v1:rs0--><p>Inside</p><!--solarix:v1:re0--></section>"));
        assert!(html.contains("<!--solarix:v1:re1--><p><!--solarix:v1:t2-->0<!--solarix:v1:te2--></p>"));
        assert!(html.contains("<!--solarix:v1:rs3--><small>Idle</small><!--solarix:v1:re3-->"));
    }
}
