include!(concat!(env!("OUT_DIR"), "/page.rs"));

#[cfg(test)]
mod tests {
    use super::Page;

    #[test]
    fn renders_server_html_with_marker() {
        let html = Page();
        assert!(html.contains("<p>"));
        assert!(html.contains("solarix:v1:t0"));
    }
}
