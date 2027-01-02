# Solarix v0.4.0

## Highlights

- **`rsx!` procedural macro**: markup is authored inside `.rs` files with
  `rsx! { ... }`. The legacy `.rsx` file compiler crate (`solarix-compiler`)
  and the `solarix-c` binary are removed from the workspace. No build step
  invokes a separate compiler.
- **New `solarix-macros` crate**: dual-target client/SSR code generation, span
  diagnostics, deterministic marker IDs per `rsx!` invocation.
- **Context and store**: `createContext`, `useContext`, `<ctx.Provider>`,
  `Context::provide`, `ContextProviderProps<T>`, and `createStore`.
  Client context values live in the provider `OwnerScope` and are dropped on
  disposal; SSR uses an RAII provider guard.
- **`SpreadProps`**: opt-in `{...props}` spreading on native elements through
  `solarix::spread_props` (values: `bool`, `i32`, `String`, `&'static str`).
- **CLI and scaffold**: `solarix new`/`init` generate `src/app.rs` with `rsx!`,
  watcher tracks `.rs`/.css, tree pass mirrors `.rs` without transpiling, and
  `solarix build` produces `ssr` or `static` output.
- **`cargo-solarix` binary**: the `cargo-solarix` crate now also builds a
  `cargo-solarix` binary, enabling `cargo solarix new`, `cargo solarix dev`,
  `cargo solarix build`, and `cargo solarix init` — matching the `cargo-dioxus`,
  `cargo-sycamore`, and `cargo-yew` convention.
- **Router preserved**: `<Router>`, `<Route>`, `<Link>`, `use_params`,
  `use_query`, and `navigate` work inside `rsx!` on both targets.
- **Examples migrated** to `.rs` with `rsx!`.
- **Scripts renamed** from `verify-v020-*` to `verify-v040-*` and updated for
  `rsx!`.
- **Legacy crate removed**: `solarix-compiler` is no longer part of the
  workspace or release package set.

## Compatibility and known limits

- No Virtual DOM, fragments, keyed reconciliation, Suspense/streaming SSR,
  granular hydration, event delegation, or `Send`/`Sync`.
- `css!` and `.rsx` module pre-passes are removed; use assets/`include_str!` and
  native `mod` declarations.
- Each `rsx!` invocation owns its slot ID space; nested component templates may
  reuse marker IDs across templates.
- Browser gates need ChromeDriver.
