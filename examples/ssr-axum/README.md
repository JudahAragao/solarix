# SSR / hydration example

The workspace has the required `ui`, `server` and `client` crates. `ui` builds
the same `src/page.rsx` twice: native SSR returns `String`, while the WASM
target returns `solarix_dom::DomNode`. The server uses Axum and the client
validates the existing root strictly before generated effects/listeners are
activated.

Run native SSR with:

```bash
cargo run --manifest-path examples/ssr-axum/Cargo.toml -p solarix-example-server
```

The browser integration tests supply the server HTML, adopt the existing
`<main>` node, hydrate a component with `Children`, transition a conditional
range, update the hydrated text node, and reject a mismatched root before any
listener is attached.
