# Design — Multi-file `.rsx` + CSS import (v0.2.0 addendum)

Date: 2026-12-30
Status: approved by owner (Proposal 1-A and 2-A), awaiting
builder check and implementation plan.

## 1. Intent and rationale

The v0.2.0 contract today compiles **a single** `.rsx` (`app.source`) and has
no CSS mechanism. This addendum adds two capabilities while keeping the
version 0.2.0 and all invariants:

1. **Components in separate `.rsx` files** — `src/menu.rsx` imported into
   `src/app.rsx` with `mod menu; use menu::Menu;` (Rust syntax, no new syntax).
2. **CSS import inside `.rsx`** — top-level directive
   `css!("menu.css")` embeds CSS in generated output; the document receives a
   single `<style data-solarix-css="…">` in `<head>`.

Why: without this, the entire app lives in a single file and there is no
contracted way to style components.

## 2. Goals

- `mod menu;` + `use menu::Menu;` in `app.rsx` works on client (WASM) and
  SSR, in `solarix dev`, `solarix build` (ssr and static) and production,
  with the same module tree on both targets.
- `css!("rel/path.css")` as a top-level item in any `.rsx` of the tree:
  single injection per key in `<head>`, adopted on hydration, updated on HMR
  without reload.
- Determinism: same source → same output, stable style order
  (depth-first discovery, source order).
- Contract changes enter the same change set (AGENTS.md §14).

## 3. Non-goals (out of scope for this addendum)

- CSS modules / class scoping / name hashing.
- Third-party `@import`, preprocessors (Sass/Less), `url()` rewriting.
- Inline body in `css!` (only file path in string literal).
- JSX-like syntax `import Menu from "./menu.rsx"`.
- Compile `.rsx` outside the module tree reachable from the entrypoint.
- Multi-file support in single-file CLI `solarix-c` or in example `build.rs`
  patterns (remain single-file; documented).
- Per-module HMR: any change continues to rebuild the entire generation
  (current watcher behavior).
- Serve `.css` as hashed asset / `<link rel="stylesheet">`.

## 4. Constraints

- AGENTS.md: `rustc` authoritative; no new syntax where Rust resolves; output
  deterministic; strict hydration validates only inside root; no new
  dependencies; `src/generated/` scope is build-owned.
- Hydration: styles must stay **outside** `<div id="root">` — SSR
  renders only the root's inner content, so CSS goes in `<head>`
  via document assembler, never as sibling of SSR content.
- The generation pipeline (client + SSR) must continue compiling the same
  source twice without diverging slot IDs.

## 5. Approaches considered

### 5.1 Multi-file output layout

- **(A) Per-target mirror with `mod.rs` entry — CHOSEN.**
  `src/generated/client/mod.rs` + mirror (`client/menu.rs`,
  `client/menu/item.rs`…); `src/generated/ssr/mod.rs` + identical mirror;
  `src/generated/styles.rs` shared. Original `mod menu;` preserved
  without rewrite; rustc resolves everything by native rules.
  Spike validated: `mod` inside `include!` resolves relative to the
  included file; real-file submodule follows `foo.rs` → `foo/` rule.
- **(B) Rewrite `mod name;` → `#[path = "…"]`** — rejected: compiler magic,
  depends on span inside `include!`, more test axes.
- **(C) Single flattened output shared between targets** — rejected: type
  collision (`DomNode` vs HTML) between client and SSR.

### 5.2 CSS delivery

- **(A) Embedded CSS + `<style>` in `<head>` — CHOSEN.** No asset pipeline;
  works same in dev, SSR, static, and production; live swap on HMR.
- **(B) Asset + `<link>` with hash** — rejected: requires manifest, MIME,
  new server route; irrelevant benefit at target size.

### 5.3 CSS import syntax

- **(A) `css!("path.css");` as top-level item — CHOSEN.** Ordinary Rust
  item; compiler recognizes macro at top level; own diagnostic if in
  invalid position.
- **(B) Tag attribute (`<style href=…>`)** — rejected: mixes CSS with
  node/template model and would create a new dynamic node.

## 6. Decided design

### 6.1 Multi-file discovery and compilation

- Entry = `[app] source` (unchanged, e.g., `src/app.rsx`).
- Compiler reports top-level module decls (`mod name;` / `pub mod name;`)
  in artifact — CLI resolves `name` to `<declarer dir>/name.rsx` **or**
  `<dir>/name/mod.rsx` (directory form, accepted by rustc). Transitive
  discovery from entry; only reachable files are compiled.
- If neither `.rsx` form exists (including when pure `name.rs` exists),
  CLI emits explicit diagnostic `E-MOD-SOURCE` pointing to the decl and
  expected file — never lets rustc fail with confusing
  `src/generated/…` path, and never copies pure `.rs` to mirrors
  (relative paths/`include_str!` inside would break and content would
  be subject to a target it may not support). Workaround
  documented: convert to `.rsx` or declare module from a hand-written
  file (`src/client.rs`).
- Output: `src/generated/client/mod.rs` (entry) + mirror of tree under
  `src/generated/client/`; same for `src/generated/ssr/`. Scaffold
  templates change `include!` to `include!("generated/client/mod.rs")`
  and `include!("../generated/ssr/mod.rs")`.
- `use menu::Menu;` works via uniform paths in same scope as `mod`
  (spike confirmed). `mod name;` without `name.rsx` and without
  `name.rs` remains rustc's own error (message points to
  `src/generated/…`, acceptable; documented).
- Watcher: now also observes `.css` (besides `.rsx`), same ignore rules
  (generated/target/.git). Any change continues to produce a complete
  new generation.
- `solarix-c` single-file and example `build.rs`: unchanged.

### 6.2 `css!` directive

- Syntax: `css!("relative/path.css");` at top of `.rsx`, path relative
  to the `.rsx` file's directory.
- Compiler recognizes `css!` outside strings/comments/chars:
  - at top level → reads file at compile time;
  - nested position → actionable diagnostic (`css!` only supported as
    top-level item);
  - non-string literal, inaccessible file → diagnostic with
    file/line/column/span and `E-CSS-*` code.
- Artifact carries `styles: Vec<(key, content)>` in discovery order
  (depth-first files, `css!` in source order), deduped by key.
  **Key = CSS path relative to project root with `/`**
  (e.g., `src/menu.css`) — so two `.rsx` importing the same file
  produce a single entry.
- Compiler gains FS access **only** for `css!`
  (read relative to declarer `.rsx` dir — signature gets implicit
  base path from source file path it already receives). Artifact
  carries resolved path **and literal span** per entry.
- Resolved path must stay within project root; outside →
  diagnostic `E-CSS-PATH` emitted **by compiler** (it normalizes
  from `file` parameter, which is always root-relative — CLI ensures
  this when passing paths), with literal span. Artifact carries
  normalized key.
- `solarix-c` (single-file) accepts `css!`: generated code embeds own
  list as `pub static __SOLARIX_CSS: &[(&str, &str)]` (with
  `#[allow(dead_code)]` when unused) — content available, no
  injection pipeline. In full pipeline, each generated file keeps
  this const and aggregator is `styles.rs` written by CLI from
  artifacts (not by parsing output).
- CLI writes `src/generated/styles.rs`:

```rust
pub static SOLARIX_STYLES: &[(&str, &str)] = &[("src/menu.css", "…")];
```

### 6.3 Document injection

- **Client**: `src/client.rs` gains `include!("generated/styles.rs");` and
  calls `solarix::dom::inject_styles(SOLARIX_STYLES)` at start of `mount()`
  and `hydrate()`. `inject_styles` behavior per key:
  1. `<style data-solarix-css="key">` exists with same content → adopts (no
     action);
  2. exists with different content → updates text (HMR case);
  3. doesn't exist → creates in `<head>`, in list order.
  Dedup by key guaranteed in aggregation. At end, removes from `document`
  any `<style data-solarix-css>` whose key is no longer in list
  (css removed between generations).
- **SSR/dev/production**: existing document assemblers in
  `cargo-solarix` (paths that resolve/inject shell — dev server,
  `run_ssr_server`, `render_production_shell`, prerender) now inject
  style tags before `</head>`, same order and key. Content is
  escaped for `<style>` context: every `</` becomes `<\/`
  (in valid CSS `<` only appears inside strings, where `\/` is valid
  escape for `/`), mirroring `<script>` payload rule.
- **Hydration**: styles live in `<head>`, outside validated root — no
  change to strict validation. Client adopts by attribute.
- **HMR**: `.css` change → new generation → root HMR (dispose + mount) →
  `inject_styles` updates only changed content, no page reload.
- **`solarix build`**: `render_production_shell` injects into shell; in
  static mode prerender remains body-only.

### 6.4 Contract points to update (same change set, AGENTS.md §14)

| Document | Change |
|---|---|
| `IMPLEMENTATION_CONTRACT_ADDENDUM.md` | new decisions: multi-`.rsx` module tree, `generated/{client,ssr}` layout, `css!` directive, head injection |
| `AGENTS.md` | §11.1 authorizes the two capabilities; §5 (compiler rules: `css!`, module decls) |
| `DEV_SERVER_SPEC.md` | `app.source` ceases to be "single entrypoint" (becomes tree root); watcher observes `.css`; head style injection; test gates |
| `COMPILER_SPEC.md` | `css!`, module decl reporting, styles in artifact |
| `DOM_RUNTIME_SPEC.md` | `inject_styles` (client): adopt/update/create by key, prune stale keys |
| `IMPLEMENTATION_PLAN.md` / `IMPLEMENTATION_QUESTIONNAIRE.md` | addendum registration (addendum prevails) |
| `SOLARIX_ALL_SPECS.md` | regenerated by `scripts/generate-all-specs.sh` |
| `MIGRATION_GUIDE_v0.2.0.md` / `RELEASE_NOTES_v0.2.0.md` | addendum note |

### 6.5 Scaffolded app migration

v0.2.0 **was not published** (crates.io only has 0.1.0) — no compat
shim. Scaffold `include!` paths change:
- `include!("generated/app_client.rs")` → `include!("generated/client/mod.rs")`
- `include!("../generated/app_ssr.rs")` → `include!("../generated/ssr/mod.rs")`

`solarix dev` detects stale includes and fails with diagnostic pointing to
`MIGRATION_GUIDE_v0.2.0.md` (code `E-SCAFFOLD-STALE`).

## 7. Minimum test gates (§13)

- E2E: **default scaffold unchanged** (still only `app.rsx`, no demo);
  scaffold test creates `menu.rsx` + `menu.css` with `css!` on top of
  scaffold and verifies: `cargo run` runs, SSR returns `<style>` in
  `<head>` before root, client hydrates cleanly, editing `menu.css`
  triggers new generation. Production gate without dev material unchanged.

- Compiler: compile-pass/fail fixtures — valid `css!`, missing file,
  invalid literal, nested `css!`, `mod` reported, style order/dedup in
  artifact, `solarix-c` output with `__SOLARIX_CSS`.
- CLI: transitive discovery (entry → menu → item), `name/mod.rsx` form,
  mirrored layout on both targets, `E-MOD-SOURCE` for `mod` without `.rsx`,
  aggregated `styles.rs`, out-of-project path rejected with span,
  stale-include detection post-migration, watcher fires on `.css`,
  dev/build shell contains `<style>` with key and escaping.
- SSR: `</style` escaping, deterministic order, body intact
  (styles never appear inside root).
- DOM (wasm): `inject_styles` — create, dedup, adopt equal, update
  different (HMR), prune stale key.

## 8. Known risks

- `include!` pattern validated by spike on project toolchain
  (rust-toolchain.toml); if toolchain changes, scaffold E2E test catches it.
- Multiple document assembly paths in `cargo-solarix`; two points
  already mapped (`render_html`, `render_production_shell`), but one
  test per mode (dev ssr on/off, build ssr/static) ensures no path
  misses styles or duplicates them.
- Path rewrites in existing CLI tests (asserts on
  `src/generated/app_client.rs`) — expected churn, accepted.

## 9. What's left for the builder

- Position style injection at the **two** already-mapped document
  assembly points: `render_html` (dev, ssr on/off — accompanies
  `inject_dev_block`) and `render_production_shell` (build, ssr/static).
  `run_ssr_server` unchanged: child only replaces
  `__SOLARIX_SSR_CONTENT__` in shell that already contains styles.
- Pass styles from compilation step to `render_html` (currently this
  function receives root/config/generation — current generation must
  carry artifacts).
- Detail `css!` recognition using existing scanner/lexical states (no
  loose regex on source).
- Generalize generated→`.rsx` diagnostic remapping from
  `run_cargo_build` to multiple mirrored files (same `generated_file`/
  source-map pair, one per reached file).
- Choose existing DOM test pattern (wasm-bindgen-test already used in
  repo) for `inject_styles`.
- Decide `E-CSS-*`/`E-MOD-SOURCE` diagnostic codes following current
  pattern.