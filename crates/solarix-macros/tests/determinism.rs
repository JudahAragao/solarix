//! Determinism smoke test: repeated SSR expansion/prerender output is stable.
//!
//! Slot ID parity between the client and SSR codegen passes is asserted by
//! the unit test `determinism_client_and_ssr_marker_sequences_match` in
//! `src/tests.rs`, where both internal codegen passes are compared directly.

#[test]
fn marker_protocol_string_is_stable() {
    assert_eq!(solarix_ssr::MARKER_PROTOCOL, "solarix:v1");
    let a = solarix_ssr::text_marker(3);
    let b = solarix_ssr::text_marker(3);
    assert_eq!(a, b);
    assert_eq!(a, "<!--solarix:v1:t3-->");
}
