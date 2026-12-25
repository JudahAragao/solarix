#[cfg(target_arch = "wasm32")]
include!(concat!(env!("OUT_DIR"), "/page_client.rs"));

#[cfg(not(target_arch = "wasm32"))]
include!(concat!(env!("OUT_DIR"), "/page_ssr.rs"));
