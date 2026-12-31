//! Shared route matching and native SSR router rendering.
//!
//! Route matching is pure and shared with the WASM client so SSR and the
//! client always choose the same route for the same path. The SSR renderer
//! emits only the matched page between the router's stable range anchors;
//! it never builds a virtual tree.

use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::TrustedHtml;

/// Maximum number of guard redirects followed for one navigation.
pub const ROUTER_REDIRECT_LIMIT: usize = 8;

/// A route declaration as consumed by the SSR router runtime.
#[derive(Clone, Copy)]
pub struct Route {
    pub path: &'static str,
    pub page: fn() -> TrustedHtml,
    pub scroll: bool,
    pub guard: Option<fn() -> Option<&'static str>>,
}

/// Splits a path or href into its pathname and query string (without `?`).
pub fn split_path_query(href: &str) -> (&str, &str) {
    match href.split_once('?') {
        Some((path, query)) => (path, query),
        None => (href, ""),
    }
}

/// Matches one route pattern against a pathname.
///
/// Static segments match exactly, `:name` captures one non-empty segment, and
/// `*` matches any path as a fallback. Trailing slashes are significant.
pub fn match_route(pattern: &str, path: &str) -> Option<BTreeMap<String, String>> {
    if pattern == "*" {
        return path.starts_with('/').then(BTreeMap::new);
    }
    if !pattern.starts_with('/') || !path.starts_with('/') {
        return None;
    }
    let pattern_segments: Vec<&str> = pattern[1..].split('/').collect();
    let path_segments: Vec<&str> = path[1..].split('/').collect();
    if pattern_segments.len() != path_segments.len() {
        return None;
    }
    let mut params = BTreeMap::new();
    for (pattern_segment, path_segment) in pattern_segments.iter().zip(path_segments.iter()) {
        if let Some(name) = pattern_segment.strip_prefix(':') {
            if name.is_empty() || path_segment.is_empty() {
                return None;
            }
            params.insert((*name).to_owned(), (*path_segment).to_owned());
        } else if pattern_segment != path_segment {
            return None;
        }
    }
    Some(params)
}

/// Matches a pathname against ordered route patterns, returning the first
/// matching index and its captured parameters.
pub fn match_routes(
    path: &str,
    patterns: &[&'static str],
) -> Option<(usize, BTreeMap<String, String>)> {
    for (index, pattern) in patterns.iter().enumerate() {
        if let Some(params) = match_route(pattern, path) {
            return Some((index, params));
        }
    }
    None
}

/// Parses a query string into a map. Percent escapes and `+` are decoded.
pub fn parse_query(search: &str) -> BTreeMap<String, String> {
    let search = search.strip_prefix('?').unwrap_or(search);
    let mut values = BTreeMap::new();
    for pair in search.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        values.insert(decode_component(key), decode_component(value));
    }
    values
}

fn decode_component(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                output.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                match (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2])) {
                    (Some(high), Some(low)) => {
                        output.push((high << 4) | low);
                        index += 3;
                    }
                    _ => {
                        output.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                output.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

thread_local! {
    static CURRENT_PATH: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Sets the request path used by [`render_router`].
pub fn set_router_path(path: &str) {
    let (pathname, _) = split_path_query(path);
    CURRENT_PATH.with(|current| *current.borrow_mut() = pathname.to_owned());
}

/// Returns the request path used by [`render_router`].
pub fn current_router_path() -> String {
    CURRENT_PATH.with(|current| {
        let path = current.borrow();
        if path.is_empty() {
            "/".to_owned()
        } else {
            path.clone()
        }
    })
}

struct RouterPathGuard {
    previous: String,
}

impl Drop for RouterPathGuard {
    fn drop(&mut self) {
        let previous = std::mem::take(&mut self.previous);
        CURRENT_PATH.with(|current| *current.borrow_mut() = previous);
    }
}

/// Runs `render` with the SSR router path set, restoring the previous path
/// even when `render` unwinds.
pub fn with_router_path<R>(path: &str, render: impl FnOnce() -> R) -> R {
    let previous = CURRENT_PATH.with(|current| std::mem::take(&mut *current.borrow_mut()));
    let _guard = RouterPathGuard { previous };
    set_router_path(path);
    render()
}

/// Renders only the page matching the current request path.
///
/// Guards are evaluated once per candidate route; a redirect cancels the
/// guarded page and re-matches the redirect target. If nothing matches and no
/// `*` route was declared, the output is empty.
pub fn render_router(routes: &[Route]) -> TrustedHtml {
    let mut path = current_router_path();
    for _ in 0..=ROUTER_REDIRECT_LIMIT {
        let patterns: Vec<&'static str> = routes.iter().map(|route| route.path).collect();
        let Some((index, _params)) = match_routes(&path, &patterns) else {
            return TrustedHtml::from_trusted_string(String::new());
        };
        let Some(route) = routes.get(index) else {
            return TrustedHtml::from_trusted_string(String::new());
        };
        if let Some(guard) = route.guard
            && let Some(target) = guard()
        {
            path = split_path_query(target).0.to_owned();
            continue;
        }
        return (route.page)();
    }
    TrustedHtml::from_trusted_string(String::new())
}

/// Renders `routes` for an explicit path.
pub fn render_router_for_path(routes: &[Route], path: &str) -> TrustedHtml {
    with_router_path(path, || render_router(routes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> TrustedHtml {
        TrustedHtml::from_text("Home")
    }
    fn about() -> TrustedHtml {
        TrustedHtml::from_text("About")
    }
    fn post() -> TrustedHtml {
        TrustedHtml::from_text("Post")
    }
    fn not_found() -> TrustedHtml {
        TrustedHtml::from_text("Not found")
    }

    const ROUTES: &[Route] = &[
        Route {
            path: "/",
            page: home,
            scroll: false,
            guard: None,
        },
        Route {
            path: "/about",
            page: about,
            scroll: false,
            guard: None,
        },
        Route {
            path: "/post/:id",
            page: post,
            scroll: false,
            guard: None,
        },
        Route {
            path: "/post/:id/comments/:cid",
            page: post,
            scroll: false,
            guard: None,
        },
        Route {
            path: "*",
            page: not_found,
            scroll: false,
            guard: None,
        },
    ];

    #[test]
    fn matches_static_parameter_and_fallback_routes_in_order() {
        assert_eq!(match_route("/", "/").expect("root").len(), 0);
        assert!(match_route("/about", "/about").is_some());
        assert!(match_route("/about", "/about/").is_none());
        assert!(match_route("/about/", "/about").is_none());
        let params = match_route("/post/:id", "/post/42").expect("param");
        assert_eq!(params.get("id").map(String::as_str), Some("42"));
        assert!(match_route("/post/:id", "/post/42/comments").is_none());
        assert!(match_route("/post/:id", "/post/").is_none());
        let composed =
            match_route("/post/:id/comments/:cid", "/post/7/comments/9").expect("composed");
        assert_eq!(composed.get("id").map(String::as_str), Some("7"));
        assert_eq!(composed.get("cid").map(String::as_str), Some("9"));
        assert!(match_route("*", "/anything/else").is_some());
    }

    #[test]
    fn match_routes_returns_first_declaration() {
        let patterns = ["/about", "/:section", "*"];
        let (index, params) = match_routes("/about", &patterns).expect("static wins");
        assert_eq!(index, 0);
        assert!(params.is_empty());
        let (index, params) = match_routes("/post", &patterns).expect("param second");
        assert_eq!(index, 1);
        assert_eq!(params.get("section").map(String::as_str), Some("post"));
        let (index, _) = match_routes("/a/b", &patterns).expect("fallback");
        assert_eq!(index, 2);
    }

    #[test]
    fn parses_query_strings_with_decoding() {
        assert!(parse_query("").is_empty());
        let values = parse_query("?a=1&b=two+words&c=%2Fpath");
        assert_eq!(values.get("a").map(String::as_str), Some("1"));
        assert_eq!(values.get("b").map(String::as_str), Some("two words"));
        assert_eq!(values.get("c").map(String::as_str), Some("/path"));
        let flag = parse_query("flag");
        assert_eq!(flag.get("flag").map(String::as_str), Some(""));
    }

    #[test]
    fn ssr_renders_only_the_matched_route() {
        assert_eq!(render_router_for_path(ROUTES, "/").into_string(), "Home");
        assert_eq!(
            render_router_for_path(ROUTES, "/about").into_string(),
            "About"
        );
        let post_html = render_router_for_path(ROUTES, "/post/42").into_string();
        assert_eq!(post_html, "Post");
        assert_eq!(
            render_router_for_path(ROUTES, "/unknown").into_string(),
            "Not found"
        );
    }

    #[test]
    fn ssr_renders_composed_path_route() {
        assert_eq!(
            render_router_for_path(ROUTES, "/post/7/comments/9").into_string(),
            "Post"
        );
    }

    #[test]
    fn ssr_renders_empty_when_no_route_matches() {
        let routes = &[Route {
            path: "/",
            page: home,
            scroll: false,
            guard: None,
        }];
        assert_eq!(render_router_for_path(routes, "/missing").into_string(), "");
    }

    #[test]
    fn ssr_guard_redirects_to_declared_route() {
        fn redirect_guard() -> Option<&'static str> {
            Some("/about")
        }
        fn allow_guard() -> Option<&'static str> {
            None
        }
        let routes = &[
            Route {
                path: "/dashboard",
                page: post,
                scroll: false,
                guard: Some(redirect_guard),
            },
            Route {
                path: "/about",
                page: about,
                scroll: false,
                guard: Some(allow_guard),
            },
        ];
        assert_eq!(
            render_router_for_path(routes, "/dashboard").into_string(),
            "About"
        );
    }

    #[test]
    fn with_router_path_restores_previous_path_on_unwind() {
        set_router_path("/about");
        let result = std::panic::catch_unwind(|| {
            with_router_path("/post", || {
                assert_eq!(current_router_path(), "/post");
                panic!("unwind");
            });
        });
        assert!(result.is_err());
        assert_eq!(current_router_path(), "/about");
    }

    #[test]
    fn trusted_html_from_text_escapes_markup() {
        assert_eq!(
            TrustedHtml::from_text("<b>&").into_string(),
            "&lt;b&gt;&amp;"
        );
    }

    #[test]
    fn into_html_accepts_string_and_trusted_html() {
        assert_eq!(crate::into_html(String::from("<p>hi</p>")), "<p>hi</p>");
        assert_eq!(crate::into_html(TrustedHtml::from_text("hi")), "hi");
    }

    #[test]
    fn match_route_composed_paths() {
        let params =
            match_route("/post/:id/comments/:cid", "/post/7/comments/9").expect("composed");
        assert_eq!(params.get("id").map(String::as_str), Some("7"));
        assert_eq!(params.get("cid").map(String::as_str), Some("9"));
    }

    #[test]
    fn match_route_fallback() {
        assert!(match_route("*", "/anything/else").is_some());
        assert!(match_route("*", "/very/deep/path").is_some());
    }

    #[test]
    fn match_route_no_match_without_fallback() {
        // match_route returns None when no pattern matches (no fallback "*")
        assert!(match_route("/", "/unknown").is_none());
        assert!(match_route("/about", "/unknown").is_none());
    }

    #[test]
    fn match_routes_declaration_order() {
        // Earlier routes take precedence
        let patterns = ["/post/:id", "/post/new"];
        let (index, params) = match_routes("/post/new", &patterns).expect("param first");
        assert_eq!(index, 0);
        assert_eq!(params.get("id").map(String::as_str), Some("new"));
    }

    #[test]
    fn parse_query_strings_comprehensive() {
        let query = parse_query("a=1&b=2");
        assert_eq!(query.get("a"), Some(&"1".to_owned()));
        assert_eq!(query.get("b"), Some(&"2".to_owned()));

        let query = parse_query("");
        assert!(query.is_empty());

        let query = parse_query("key=value%20with%20spaces");
        assert_eq!(query.get("key"), Some(&"value with spaces".to_owned()));

        // Last value wins for duplicate keys (BTreeMap::insert overwrites)
        let query = parse_query("a=1&a=2");
        assert_eq!(query.get("a"), Some(&"2".to_owned()));
    }

    #[test]
    fn split_path_query_comprehensive() {
        let (path, query) = split_path_query("/path?a=1&b=2");
        assert_eq!(path, "/path");
        assert_eq!(query, "a=1&b=2");

        let (path, query) = split_path_query("/path");
        assert_eq!(path, "/path");
        assert_eq!(query, "");

        let (path, query) = split_path_query("/?a=1");
        assert_eq!(path, "/");
        assert_eq!(query, "a=1");
    }
}
