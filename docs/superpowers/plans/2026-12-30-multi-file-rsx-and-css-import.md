# Multi-file `.rsx` + `css!` Import Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add to v0.2.0 (a) import of separate `.rsx` components via `mod name; use name::X;` and (b) CSS import via `css!("file.css")` directive, with single injection in `<head>`, without changing version.

**Architecture:** Compiler gains a lexical pre-pass that recognizes `css!` and top-level `mod` decls, reads CSS at compile time, returns `styles`/`modules` in artifact. `cargo-solarix` compiles module tree reachable from `[app] source`, mirrors it to `src/generated/client/` and `src/generated/ssr/` (entry = `mod.rs`, native rustc resolution inside `include!` — spike validated), aggregates `src/generated/styles.rs`, injects `<style data-solarix-css>` in `<head>` at two document mount points. Client adopts/updates/prunes styles in `mount`/`hydrate`.

**Tech Stack:** Rust 2024, `std` only (no new deps), `web-sys`/`wasm-bindgen` for `inject_styles`, `wasm-bindgen-test` for DOM tests, `tempdir` tests for CLI.

**Spec:** `docs/superpowers/specs/2026-12-30-multi-file-rsx-and-css-import-design.md` (must read alongside — this plan argues from it).

## Global Constraints

- Version remains **0.2.0**; no v0.1.0 invariant relaxed (AGENTS.md §3).
- No new deps in any `Cargo.toml`.
- Deterministic output: same source → same bytes; style order = discovery order (entry first, `css!` in source order, dedup by key keeping first).
- Style key = CSS path relative to project root with `/` (e.g., `src/menu.css`); HTML escaping in `<style>` context: every `</` becomes `<\/` **only** at document assembly (not in generated code).
- New diagnostic codes: `E-CSS-SYNTAX`, `E-CSS-POSITION`, `E-CSS-FILE`, `E-CSS-PATH`, `E-CSS-BASE`, `E-MOD-SOURCE`, `E-SCAFFOLD-STALE` — all with file/line/column/span and actionable message.
- `src/generated/` remains build-owned; never serve `.css`/`.rsx` as new route.
- No `unwrap`/`expect` on user input, fs, or DOM paths.
- Generated layout (design §6.1 decision): entry at `src/generated/{client,ssr}/mod.rs`, siblings mirrored under same directory, `src/generated/styles.rs` shared (only client consumes it).

## Review Focus

These are failure modes the design implies but no single task covers — each line points to the test that pins it:

1. **Rustc diagnostic from nested `.rsx` must remap to correct `.rsx`** (today `cargo_diagnostics` takes single `generated_file`) → Task 5 test: forced type error in `menu.rsx` must report `file = src/menu.rsx`.
2. **Styles must never land inside `<div id=root">`** (would break strict hydration) → Task 5 test: dev/build HTML has `<style>` before root, and SSR content (token `__SOLARIX_SSR_CONTENT__`) has no `<style>`.
3. **HMR**: `<style>` content changed → updates without reload; key removed → prune → wasm test Task 3 (`inject_styles` updates different, keeps equal, prunes absent).
4. **Lexical scan false positives**: `css!`/`mod` inside string, comment, char, raw string, macro body, identifier (`model`), field access (`x.css`) → tests in Tasks 1 and 2.
5. **Pipeline determinism**: two `compile_tree` runs on same source produce byte-identical generated tree and same style order → Task 4 test.

---

### Task 1: Compiler — `compile_artifact_at` API, new artifact fields, `css!` directive

**Files:**
- Modify: `crates/solarix-compiler/src/lib.rs` (API, `CompileArtifact`, pre-pass)
- Create: `crates/solarix-compiler/src/directives.rs` (lexical scan for `css!`)
- Modify: `crates/solarix-compiler/src/main.rs` (use API with base)
- Test: `crates/solarix-compiler/tests/compiler.rs`

**Interfaces:**
- Consumes: `Diagnostic::at(file, source, span, code, message)` (existing), `Target` (existing).
- Produces (used by Tasks 4/5/6):
  ```rust
  pub fn compile_artifact_at(
      source: &str, file: &str, base: Option<&Path>, target: Target,
  ) -> Result<CompileArtifact, Vec<Diagnostic>>;
  // compile_artifact(source, file, target) delegates with base = None.

  pub struct CompileArtifact {
      pub code: String,
      pub source_map: Vec<SourceMapEntry>,
      pub modules: Vec<ModuleDecl>,   // Task 2 fills; Task 1 adds field
      pub styles: Vec<StyleEntry>,
  }
  pub struct StyleEntry { pub key: String, pub content: String, pub line: usize, pub column: usize }
  ```
  `StyleEntry.key` = path relative to root normalized from `file` (param, e.g., `"src/app.rsx"`) + `css!` literal; `content` = content read via `base.join(literal)`.
  `solarix-c` `main.rs` calls `compile_artifact_at(&source, &input_display, input.parent(), target)` and writes `.code`.

- [ ] **Step 1: Write failing tests** (in `tests/compiler.rs`; uses `tempdir` like existing fixtures):
  - `css_directive_embeds_stylesheet_and_reports_style`: `src/app.rsx` with `css!("app.css");` + `base` pointing to dir with `app.css` → artifact has `styles == [("src/app.css", content)]`, `code` does **not** contain `css!`, contains `pub static __SOLARIX_CSS` with content.
  - `css_directive_missing_file_diagnoses`: nonexistent file → `Err` with `code == "E-CSS-FILE"`, `line/col` pointing at literal.
  - `css_directive_non_string_literal_diagnoses`: `css!(42);` → `E-CSS-SYNTAX`.
  - `css_directive_nested_position_diagnoses`: `fn f() { css!("x.css"); }` → `E-CSS-POSITION`.
  - `css_directive_in_string_or_comment_is_ignored`: source containing `// css!("a.css");` and `let s = "css!(\"b.css\")";` → `styles` empty, `css!` preserved in code.
  - `css_directive_path_escape_diagnoses`: `css!("../fora.css")` → `E-CSS-PATH`.
  - `css_without_base_diagnoses`: `compile_artifact` (no base) + `css!` → `E-CSS-BASE`.
  - `css_directive_without_semicolon_diagnoses`: `css!("a.css")` without `;` → `E-CSS-SYNTAX`.
  - `css_multiple_directives_single_const`: two `css!` in same file → single `__SOLARIX_CSS` with both entries in source order.
  - `css_content_multiple_css_files` (order): call twice with different files → order = source order.
- [ ] **Step 2: Run and verify fail**
  Run: `cargo test -p solarix-compiler --test compiler css_`
  Expected: FAIL (symbol `compile_artifact_at` missing / fields absent).
- [ ] **Step 3: Implement `directives.rs`**
  Pre-pass over source with state machine (reuse `lex.rs` patterns for normal/raw/byte strings, char, lifetime, line comment, nested block comment — **regex on source forbidden**, AGENTS §5.1): `{}` depth tracked outside these states; `css` as whole word followed by `!` (not preceded by `.` nor part of another identifier) at depth 0 starts directive; parse `(` simple-string-literal `)` `;`. Returns `Vec<CssDirective { span, literal, line, column }>` + `E-CSS-*` diagnostics at wrong positions. Recognized `css!` **replaced** in output: first occurrence becomes `pub static __SOLARIX_CSS: &[(&str, &str)] = &[…]` (content as Rust literal via `format!("{:?}", content)`), subsequent become empty. Literal escaped with `#[allow(dead_code)]`.
- [ ] **Step 4: Path normalization and reading**
  `key` = `Path::new(file).parent()` + literal, lexically normalized (`ParentDir` components pop; pop beyond start, absolute or empty → `E-CSS-PATH` with span). Read: `fs::read_to_string(base.join(literal))` → fail → `E-CSS-FILE` (message cites path and suggests checking literal). `base == None` → `E-CSS-BASE` before any read. `compile_artifact_at` orchestrates: calls scan, applies replacement to source **before** normal codegen flow (final `code` comes from existing pipeline), collects `styles` in source order. `compile_artifact` becomes wrapper with `base = None`.
- [ ] **Step 5: Run and verify pass**
  Run: `cargo test -p solarix-compiler --test compiler css_` → PASS; then full `cargo test -p solarix-compiler` → PASS (no existing test breaks).
- [ ] **Step 6: Commit**
  `git add crates/solarix-compiler && git commit -m "compiler: css! directive with artifact styles"`

---

### Task 2: Compiler — module decls in artifact

**Files:**
- Modify: `crates/solarix-compiler/src/directives.rs` (same pre-pass as Task 1)
- Modify: `crates/solarix-compiler/src/lib.rs` (`ModuleDecl`)
- Test: `crates/solarix-compiler/tests/compiler.rs`

**Interfaces:**
- Consumes: pre-pass infra from Task 1.
- Produces (used by Task 4):
  ```rust
  pub struct ModuleDecl { pub name: String, pub line: usize, pub column: usize }
  // CompileArtifact.modules: decls in source order
  ```

- [ ] **Step 1: Failing tests** (in `tests/compiler.rs`):
  - `module_decls_reported_in_source_order`: `mod menu;\npub mod ui;\n` → `modules == ["menu", "ui"]` with correct line/col.
  - `inline_mod_not_reported`: `mod menu { }` → empty.
  - `mod_in_string_or_macro_not_reported`: `println!("mod x;")` and `macro_rules! m { () => { mod q; }; }` → empty.
  - `path_attributed_mod_not_reported`: `#[path = "other.rs"] mod menu;` → empty (rustc handles it).
  - `identifier_containing_mod_not_reported`: `let model = 1;` and `use a::modern;` → empty.
  - `mod_decl_preserved_in_output`: `mod menu;` appears literally in generated `code` (no rewrite).
- [ ] **Step 2: Run and verify fail**
  Run: `cargo test -p solarix-compiler --test compiler module_` → FAIL.
- [ ] **Step 3: Implement in same pre-pass**
  Whole word `mod` at depth 0, optionally preceded by `pub`/`pub(...)` and `#[...]` attrs; what follows identifier is `;` (records) or `{` (inline, not recorded). If `#[path` attr ends just before (space/comment allowed between), don't record. `line/column` = span offsets via existing `line_column`. Nothing rewritten in code.
- [ ] **Step 4: Run and verify pass**
  Run: `cargo test -p solarix-compiler` → PASS.
- [ ] **Step 5: Commit**
  `git add crates/solarix-compiler && git commit -m "compiler: report top-level module decls in artifact"`

---

### Task 3: DOM — `inject_styles`

**Files:**
- Modify: `crates/solarix-dom/src/lib.rs` (new function; or `styles.rs` module if lib.rs too large — crate pattern: free functions in lib.rs)
- Test: `crates/solarix-dom/tests/dom.rs` (existing `#[wasm_bindgen_test]` pattern)

**Interfaces:**
- Consumes: `web_sys`/`js_sys` already used by crate.
- Produces (used by Task 6):
  ```rust
  pub fn inject_styles(styles: &[(&str, &str)]) -> Result<(), JsValue>;
  ```

- [ ] **Step 1: Failing tests** (in `tests/dom.rs`, following existing test style; each test cleans `document.head` at end):
  - `inject_styles_creates_tags_in_order`: two keys → two `<style data-solarix-css="k">` in head, in given order, content = value.
  - `inject_styles_adopts_identical_content`: call twice with same content → still one tag (identical, no duplicate).
  - `inject_styles_updates_changed_content`: pre-existing with old content → text replaced by new (HMR case).
  - `inject_styles_prunes_removed_keys`: two existing tags, new list only has one key → other removed from document.
- [ ] **Step 2: Run and verify fail**
  Run: `cargo test -p solarix-dom --target wasm32-unknown-unknown` (or repo's DOM test command — check `crates/solarix-dom`/scripts; if target not installed, `rustup target add wasm32-unknown-unknown`) → FAIL (function missing).
- [ ] **Step 3: Implement `inject_styles`**
  Algorithm: (1) get `document.head()` (no head → `Err` with message); (2) for each `(key, css)`: iterate head children looking for `style` with `data-solarix-css == key` (**no** `query_selector` with key — paths have special chars; compare attribute read); equal → adopts; different → `set_text_content(css)`; absent → create `style`, `set_attribute("data-solarix-css", key)`, `set_text_content(css)`, append to head; (3) collect keys from list and remove from `document` any `style[data-solarix-css]` whose attr not in set (iterate `document.getElementsByTagName("style")`). No escaping here (`textContent` is literal).
- [ ] **Step 4: Run and verify pass**
  Run: same as Step 2 → PASS; `cargo clippy -p solarix-dom --target wasm32-unknown-unknown --all-targets` no new errors.
- [ ] **Step 5: Commit**
  `git add crates/solarix-dom && git commit -m "dom: inject_styles adopt/update/prune by key"`

---

### Task 4: CLI — `compile_tree` (discovery, mirror, `styles.rs`, `E-MOD-SOURCE`)

**Files:**
- Create: `crates/cargo-solarix/src/tree.rs` (new function; module declared in `lib.rs`)
- Modify: `crates/solarix-compiler` only if needs to expose something (shouldn't)
- Test: `crates/cargo-solarix/src/lib.rs` (`mod tests`) or `crates/cargo-solarix/tests/` if pattern exists — use same place as current scaffold tests (in `lib.rs`)

**Interfaces:**
- Consumes: `compile_artifact_at`, `CompileArtifact.modules/styles`, `Config { source, .. }` (existing).
- Produces (used by Task 5):
  ```rust
  pub(crate) struct CompiledUnit {
      pub relative: String,          // "src/menu.rsx", forward slashes
      pub client: CompileArtifact,
      pub ssr: CompileArtifact,
  }
  pub(crate) struct CompiledTree {
      pub units: Vec<CompiledUnit>,          // entry first, then discovery
      pub styles: Vec<(String, String)>,     // (key, content) dedup by key, discovery order
  }
  pub(crate) fn compile_tree(root: &Path, config: &Config, generation: u64)
      -> Result<CompiledTree, DevError>;
  ```

- [ ] **Step 1: Failing tests** (tempdir with minimal hand-written scaffold — reuse existing scaffold test writing helpers):
  - `compile_tree_writes_mirrored_modules`: `src/app.rsx` with `mod menu; use menu::Menu;` + `src/menu.rsx` + `src/menu/item.rsx` with `mod item;` → `src/generated/client/mod.rs`, `client/menu.rs`, `client/menu/item.rs`, `ssr/mod.rs`, `ssr/menu.rs`, `ssr/menu/item.rs` exist; `client/menu.rs` contains `Menu`, `ssr/menu.rs` contains SSR variant.
  - `compile_tree_collects_and_dedups_styles`: `app.rsx` and `menu.rsx` import same `src/menu.css` → `styles == [("src/menu.css", …)]` single entry; order = entry before menu.
  - `compile_tree_writes_styles_rs`: `src/generated/styles.rs` contains `pub static SOLARIX_STYLES: &[(&str, &str)] = &[("src/menu.css", "…")];`.
  - `compile_tree_missing_sibling_module_diagnoses`: `mod util;` without `util.rsx` → `E-MOD-SOURCE` with `file = src/app.rsx`, `line` at decl, message citing `src/util.rsx`.
  - `compile_tree_directory_form_supported`: `mod nav;` + `src/nav/mod.rsx` → compiles to `client/nav/mod.rs`.
  - `compile_tree_is_deterministic`: run twice → all generated files byte-identical and `styles` identical.
  - `compile_tree_removes_stale_outputs`: generate with `menu.rsx`, delete `menu.rsx` (and decl), regenerate → `client/menu.rs` gone.
  - `compile_tree_entry_always_mod_rs`: `app.source = "src/views/app.rsx"` → entry at `client/mod.rs` and sibling declared there at `client/<name>.rs`.
- [ ] **Step 2: Run and verify fail**
  Run: `cargo test -p cargo-solarix compile_tree` → FAIL (module missing).
- [ ] **Step 3: Implement `compile_tree`**
  Algorithm: queue = `[config.source]`, `HashSet` of compiled paths (dedup → cycles end); per file: read (`E-SOURCE-READ` existing), `compile_artifact_at` for `Client` and `Ssr` with `base = root.join(file dir)` (compile errors → `compiler_diagnostics` existing, `generation`); per `modules` in artifact: candidates `decl_dir/<name>.rsx` and `decl_dir/<name>/mod.rsx` — if exists → enqueue (**generated path** is `gen_dir(decl).join(<name>.rs or <name>/mod.rs)` where `gen_dir` = `client/` or `ssr/` + declarer dir relative to **entry** dir); none → `E-MOD-SOURCE`. Before writing: clean `src/generated/client` and `src/generated/ssr` (recreate), write entry at `<target>/mod.rs`, rest in mirror, and aggregated `styles.rs` (dedup by key keeping first, from artifacts of **all** units in queue order). Generated filenames with `.rs` mirroring `.rsx` (`x.rsx` → `x.rs`, `x/mod.rsx` → `x/mod.rs`).
- [ ] **Step 4: Run and verify pass**
  Run: `cargo test -p cargo-solarix compile_tree` → PASS; full `cargo test -p cargo-solarix` → PASS.
- [ ] **Step 5: Commit**
  `git add crates/cargo-solarix crates/solarix-compiler && git commit -m "cli: compile module tree into mirrored generated dirs"`

---

### Task 5: CLI — full pipeline (build, dev, multi-file diagnostics, head injection, watcher)

**Files:**
- Modify: `crates/cargo-solarix/src/lib.rs` (`build_generation_inner`, `build`, `run_cargo_build`, `cargo_diagnostics`, `source_map_json`, `render_html`, `render_production_shell`, `snapshot_inputs`, `classify_changes`, `restore_generated`)
- Test: `crates/cargo-solarix/src/lib.rs` (`mod tests`)

**Interfaces:**
- Consumes: `compile_tree`, `CompiledTree` (Task 4).
- Produces:
  ```rust
  fn run_cargo_build(root: &Path, args: &[&str], phase: &str,
      maps: &[(&str, &[SourceMapEntry])],   // was: single (source_map, generated_file)
      generation: u64) -> Result<(), DevError>;
  fn render_html(root, config, generation, token, js_url, wasm_url, generation_root,
      styles: &[(String, String)]) -> Result<RenderedShell, DevError>;
  fn render_production_shell(shell: &str, config: &Config, mode: BuildMode,
      prerendered: Option<&str>, styles: &[(String, String)]) -> Result<String, DevError>;
  ```
  Existing validation calls without compilation (line ~748) pass `&[]`.

- [ ] **Step 1: Failing tests** (new, alongside existing shell/watcher tests):
  - `dev_html_contains_styles_before_head_close`: `render_html` with `styles = [("src/menu.css", ".a{}</style>")]` → output contains `<style data-solarix-css="src/menu.css">.a{}<\/style>` before `</head>` (escaping `</` verified).
  - `ssr_content_never_contains_styles`: with `config.ssr = true`, `RenderedShell.html` has style in head **and** content inside `__SOLARIX_SSR_CONTENT__` remains without `<style>` (style outside token) → ensures never inside root.
  - `production_shell_contains_styles_both_modes`: `render_production_shell` in `ssr` and `static` modes with non-empty `styles` → `<style …>` before `</head>`; with `&[]` → unchanged.
  - `cargo_diagnostics_maps_nested_generated_file`: fixture: `maps = [("src/generated/client/menu.rs", menu_entries)]` + rustc message with `file_name` at that path → `DiagnosticMessage.file == "src/menu.rsx"` (line/col from menu source map). This is Review Focus 1 test.
  - `watcher_tracks_css_and_classifies_both_targets`: `snapshot_inputs` includes `src/menu.css`; `classify_changes` with only `.css` change → `(true, true)`.
  - `generation_failure_restores_generated_tree`: write generated tree, fail a generation (broken source) → tree restored byte-for-byte (directory snapshots, replacing 2-file restore).
- [ ] **Step 2: Run and verify fail**
  Run: `cargo test -p cargo-solarix` → FAIL on new (functions with old signature/new tests).
- [ ] **Step 3: Swap two compile calls for `compile_tree`**
  In `build_generation_inner` (~1639) and `build` (~769): replace read+2×`compile_artifact`+2 writes with `compile_tree`; build `maps` = `[(gen_path, entries)]` per unit per target (client for WASM build, ssr for native build); `source_map_json` gains `"modules"` field (`{ "client": {path: entries}, "ssr": {…} }` keeping `version: 1` and current fields); `restore_generated` becomes snapshot/restore of `generated/{client,ssr}` dirs + `styles.rs`.
- [ ] **Step 4: `run_cargo_build`/`cargo_diagnostics` multi-map**
  `is_generated` now matches any `(file, map)` in slice; remap uses source_map of matched pair (same containment logic). Update two calls per build.
- [ ] **Step 5: Style injection at two assemblers**
  Helper `fn style_tags(styles: &[(String, String)]) -> String` (escapes `</`→`<\/`, orders as list, one tag per key) and insertion before `</head>` (fallback: append at end, like `inject_dev_block`). `render_html` receives `styles` and applies to `template` (before `!config.ssr` branch) — so shell written for SSR child and HTML served in client-only mode already contain them. `render_production_shell` same. `build_generation_inner` passes `&tree.styles` to `render_html`; `build` passes `&tree.styles` at lines 859/866.
- [ ] **Step 6: Watcher**
  `snapshot_inputs`: tracked includes `x == "css"`. `classify_changes`: `(Some("css"), _) => { client_changed = true; ssr_changed = true; }`.
- [ ] **Step 7: Run and verify pass**
  Run: `cargo test -p cargo-solarix` → PASS (existing + new). `cargo clippy -p cargo-solarix --all-targets` no new errors.
- [ ] **Step 8: Commit**
  `git add crates/cargo-solarix && git commit -m "cli: wire module tree, multi-file diagnostics, head style injection, css watcher"`

---

### Task 6: Scaffold, stale include detection, `solarix-c`

**Files:**
- Modify: `crates/cargo-solarix/src/lib.rs` (templates `src/client.rs`, `src/bin/solarix-ssr.rs`; `E-SCAFFOLD-STALE` validation; test asserts citing generated paths)
- Modify: `crates/solarix-compiler/src/main.rs` (already swapped in Task 1 — just confirm `--check` and usage)
- Test: `crates/cargo-solarix/src/lib.rs` (`mod tests`)

**Interfaces:**
- Consumes: `inject_styles` (Task 3), generated layout (Task 4).
- Produces: final scaffold; `E-SCAFFOLD-STALE`.

- [ ] **Step 1: Failing tests**:
  - `scaffold_client_template_includes_styles_and_injects`: template `src/client.rs` has `include!("generated/client/mod.rs");`, `include!("generated/styles.rs");` and `solarix::dom::inject_styles(SOLARIX_STYLES)?;` as **first** statement in `mount()` and `hydrate()`.
  - `scaffold_ssr_bin_includes_mirrored_entry`: bin template has `include!("../generated/ssr/mod.rs");`.
  - `stale_scaffold_include_diagnoses`: app with `src/client.rs` containing `generated/app_client.rs` → `E-SCAFFOLD-STALE` citing `MIGRATION_GUIDE_v0.2.0.md` (same for `generated/app_ssr.rs` in bin).
  - Update existing asserts citing `src/generated/app_client.rs` / `app_ssr.rs` (e.g., remap tests ~5067) to new paths `src/generated/client/mod.rs` / `ssr/mod.rs`.
- [ ] **Step 2: Run and verify fail**
  Run: `cargo test -p cargo-solarix` → FAIL.
- [ ] **Step 3: Change templates and validation**
  Templates per Interfaces. Detection: in `solarix dev` config/scaffold validation (after reading `solarix.toml`), read `src/client.rs` and `src/bin/solarix-ssr.rs` if exist; if they contain `generated/app_client.rs`/`generated/app_ssr.rs` → `E-SCAFFOLD-STALE` with migration message. Confirm `solarix-c --check` still works (uses `compile_artifact_at` with base; `--check` only validates).
- [ ] **Step 4: Run and verify pass**
  Run: `cargo test -p cargo-solarix` → PASS; `cargo test -p solarix-compiler` → PASS.
- [ ] **Step 5: Commit**
  `git add crates/cargo-solarix crates/solarix-compiler && git commit -m "scaffold: mirrored includes, style injection, stale include diagnostic"`

---

### Task 7: Contract and documentation (AGENTS §14 — same change set)

**Files:**
- Modify: `IMPLEMENTATION_CONTRACT_ADDENDUM.md`, `AGENTS.md` (§5, §11.1), `DEV_SERVER_SPEC.md` (§5 config, §7 pipeline, §11 watcher, §17 build, §20 boundaries, §13 gates), `COMPILER_SPEC.md`, `DOM_RUNTIME_SPEC.md` (`inject_styles`), `IMPLEMENTATION_PLAN.md`, `IMPLEMENTATION_QUESTIONNAIRE.md`, `MIGRATION_GUIDE_v0.2.0.md` (two `include!` swaps), `RELEASE_NOTES_v0.2.0.md`
- Run: `scripts/generate-all-specs.sh`

- [ ] **Step 1: Addendum** — record approved decisions (multi-`.rsx` via `mod`+discovery, layout `src/generated/{client,ssr}/mod.rs` mirrored, top-level `css!("…")`, root-relative key, head injection at two assemblers, E-CSS-*/E-MOD-SOURCE/E-SCAFFOLD-STALE, no CSS modules, no shim since not published).
- [ ] **Step 2: AGENTS.md** — §11.1 authorizes two capabilities in v0.2.0; §5 adds rules (lexical scan no regex, `css!` only at top, transitive discovery only `.rsx`, per-target mirror, `rustc` resolves modules).
- [ ] **Step 3: Subsystem specs** — DEV_SERVER_SPEC: `app.source` becomes tree root (remove "single entrypoint"), watcher watches `.css`, head injection, new test gate; COMPILER_SPEC: `css!`/`modules`/`styles` in artifact + codes; DOM_RUNTIME_SPEC: `inject_styles` contract (adopt/update/create/prune by key); PLAN/QUESTIONNAIRE: addendum note.
- [ ] **Step 4: Migration and notes** — MIGRATION_GUIDE: two `include!` swaps table + `E-SCAFFOLD-STALE` detection; RELEASE_NOTES_v0.2.0: section on two capabilities.
- [ ] **Step 5: Regenerate artifact**
  Run: `scripts/generate-all-specs.sh && git diff --stat SOLARIX_ALL_SPECS.md` → diff present and consistent.
- [ ] **Step 6: Commit**
  `git add '*.md' && git commit -m "docs: v0.2.0 addendum for multi-file rsx and css import"`

---

### Task 8: E2E and final verification

**Files:**
- Modify: `scripts/verify-v020-e2e.sh`, possibly `scripts/verify-v020-build.sh`

- [ ] **Step 1: Extend host e2e** — after existing scaffold: write `src/menu.rsx` (component with class), `src/menu.css`, edit `src/app.rsx` for `mod menu; use menu::Menu;` + `<Menu />`; then:
  - `cargo run` runs → `curl /` has `<style data-solarix-css="src/menu.css">` **before** `<div id="app"` (grep with order: style pos < root pos);
  - edit `menu.css` (change content) → after debounce, `curl /` shows new content (`.css` watcher);
  - `solarix build` → `target/solarix/build/index.html` has style tag.
- [ ] **Step 2: Run e2e**
  Run: `bash scripts/verify-v020-e2e.sh` → PASS.
- [ ] **Step 3: Full battery**
  Run: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `scripts/generate-all-specs.sh` (no dirty diff), `bash scripts/verify-v020-build.sh` and `bash scripts/verify-v020-production.sh` when applicable.
  Expected: all PASS; any test that **cannot** run here (ChromeDriver, wasm) reported as not run — never as passed.
- [ ] **Step 4: Commit**
  `git add scripts && git commit -m "e2e: module import + css injection scenario"`

---

## Notes for executor

- Order: 1 → 2 → 3 → 4 → 5 → 6 → 7 → 8. Tasks 1/2 and 3 parallelizable; 4 depends on 1+2; 5 on 4; 6 on 3+5; 7 and 8 at end.
- If existing test breaks due to generated path change, update assert to new path (layout is build-owned; public behavior unchanged).
- `rust-toolchain.toml` defines toolchain — run everything with it (don't install different toolchain).