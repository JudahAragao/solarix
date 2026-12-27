# Solarix examples

`counter-client` is the first executable vertical slice. Its build script
transpiles `src/counter.rsx` and the package can be checked for the WASM target:

```bash
cargo check --manifest-path examples/counter-client/Cargo.toml --target wasm32-unknown-unknown
```

`counter-ssr` exercises native generated HTML, and `ssr-axum` contains the
`ui`/`server`/`client` workspace layout. The client package has a headless
Chrome test that hydrates the SSR page and verifies the generated click
listener. `todo-list.rsx` and `form.rsx` are the source files consumed by the
executable `todo-client` and `form-client` packages. Their generated browser
tests cover iteration order and typed input properties.
