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
        assert!(html.contains("<!--solarix:v1:rs0--><section class=\"shell\">"));
        assert!(html.contains("<section class=\"shell\"><!--solarix:v1:rs0--><p>Inside</p><!--solarix:v1:re0--></section>"));
        assert!(html.contains(
            "<!--solarix:v1:re0--><p><!--solarix:v1:t1-->0<!--solarix:v1:te1--></p>"
        ));
        assert!(html.contains("<!--solarix:v1:rs2--><small>Idle</small><!--solarix:v1:re2-->"));
    }
}
