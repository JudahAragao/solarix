# Solarix v0.1.0 Contract Remediation — Implementation Plan

> Historical task-by-task instructions are retained for traceability. The
> completion table below is the authoritative status; the checkboxes are not a
> second source of truth and do not require an unavailable external skill.

**Goal:** Close every gap found in the 2026-12-25 read-only contract audit (F1–F4, M1–M10, doc drift A1–A13, and all missing §13 release-gate tests) so the repository is fully compliant with AGENTS.md and every subsystem spec.

**Architecture:** No architectural change. All work is targeted fixes inside the existing crates (`solarix-compiler`, `solarix-dom`, `solarix-reactivity`, `solarix-ssr`), plus documentation synchronization. Every behavioral fix is landed test-first; every spec text change lands in the same commit as the code it governs (AGENTS §14).

**Tech Stack:** Rust edition 2024, wasm-bindgen/web-sys, wasm-pack (headless Chrome), cargo/clippy/rustfmt. No new dependencies.

**Spec:** `AGENTS.md` (authority #1), `IMPLEMENTATION_CONTRACT_ADDENDUM.md` (#2), then the subsystem specs: `COMPILER_SPEC.md`, `DYNAMIC_RANGES_AND_LISTS_SPEC.md`, `SSR_HYDRATION_SPEC.md`, `EVENTS_SPEC.md`, `REACTIVITY_SPEC.md`, `SCHEDULER_SPEC.md`, `MEMORY_LIFECYCLE_SPEC.md`, `DOM_RUNTIME_SPEC.md`, `COMPONENT_MODEL_SPEC.md`. The audit report that produced this plan is the conversation context; each task cites the spec line it implements.

## Implementation audit — 2026-12-27

The implementation and validation status below is the current source of truth for this plan. The original step checkboxes are retained as historical work instructions; this table records what is actually evidenced in the repository.

| Tasks | Status | Evidence / remaining work |
|---|---|---|
| 1–13 | Complete | Compiler, DOM, hydration, range, ownership, diagnostics, marker-index and remount behavior are implemented and covered by native/browser tests. |
| 14 | Complete | Client and SSR now use the shared depth-first `walk_nodes` traversal with target-specific output hooks; the rich marker parity test remains as a regression guard. |
| 15–19 | Complete | Generated Axum template, WASM scheduler, native reactivity edge cases, spec clarifications and event descriptor validation are implemented and locally validated. |
| 20 | Complete | Client fixtures are generated and compiled by a temporary Cargo project with real `solarix-dom`/`solarix-reactivity` dependencies for `wasm32-unknown-unknown`; SSR/client compiler fixtures also remain covered. |
| 21 | Complete | Explicit SSR serialization failure, determinism, SVG namespace rejection, scanner C-string handling, diagnostic-code assertions and runtime marker identity parity are covered. |
| 22–25 | Complete with target limitation recorded | `scripts/generate-all-specs.sh` deterministically regenerates and `--check` verifies the consolidated document. Panic behavior is covered by native RAII/reactivity tests and WASM DOM tests; a native `hydrate_existing` test is impossible because `solarix-dom` is intentionally WASM-only, so the limitation is documented rather than faked. |
| 26 | Complete | Release commit and annotated tag `v0.1.0` are created; the tag is pushed to the configured `origin` remote after the local gates passed. |

The v0.1.0 remediation is closed. New v0.2.0 implementation work is tracked
by `IMPLEMENTATION_PLAN.md`, `DEV_SERVER_SPEC.md` and the v0.2.0 release gate;
the unchecked historical steps below are retained only as audit evidence.

The local release gates that have been run are listed in the completion report. Remote GitHub Actions and release tagging remain external gates, not silently assumed results.

## Global Constraints

- AGENTS §3 invariants hold for every task: no VDOM, no component re-execution, no keyed diffing, `.rsx → .rs → rustc`, single-threaded `Rc/Weak/RefCell` reactivity, JSX-like syntax only.
- AGENTS §11 out-of-scope list: nothing in this plan adds fragments, spreads, `rsx!`, directives, streaming, router, global state, or `Send`/`Sync`.
- No new dependencies (AGENTS §15).
- Every task ends green on: `cargo fmt --all -- --check`, `cargo test --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, and (for runtime tasks) `cargo check --workspace --target wasm32-unknown-unknown` + the relevant `wasm-pack test --headless --chrome` commands.
- Determinism: no randomness/clocks/map-iteration-order in generated or hydration paths.
- Diagnostic codes follow the existing `E-UPPER_SNAKE` convention with `file:line:column` display.
- Spec text changes (Tasks 7, 18, 22, 25) update the spec in the same commit as the code — AGENTS §14.

## Decisions embedded in this plan (approved by accepting this plan)

- **D1 (Task 7) — DEFINITIVE:** "Unsupported expression result categories" (COMPILER_SPEC:66) is implemented as an **exhaustive syntactic category list** (the compiler is not a type checker — COMPILER_SPEC:1). Diagnosed as `E-UNSUPPORTED_EXPR`: **(a)** empty slot `{}`; **(b)** top-level assignment expression (`x = y`, excluding `==`, `=>`, `>=`, `<=`, `!=`); **(c)** block whose last statement ends in `;` with no final expression (yields `()`); **(d)** slot containing only item declarations (`fn`/`struct`/`enum`/`impl`/`trait`/`mod`/`use` at top level, no final expression). Type-level category errors remain `rustc`'s job. COMPILER_SPEC §7 is amended with this exact list in the same commit, and a spec-mirroring test keeps code and spec from drifting.
- **D2 (Task 26):** `RELEASE_NOTES.md` claims v0.1.0 released but no git tag exists. Preferred: create annotated tag `v0.1.0` on the release commit after all tasks merge. Fallback if tagging is undesired: reword RELEASE_NOTES to "prepared for release".
- **D3 (Task 9):** `<br>text` (void element followed by sibling content with no explicit close tag) keeps current JSX-like sibling semantics; only the misleading `E-VOID_CHILDREN` message is fixed.
- **D4 (Task 3) — DEFINITIVE:** Marker-ID uniqueness is guaranteed **by construction**, not by a test: one `next_slot` counter is threaded from the top-level builder into every fragment/component-children builder, so IDs are unique per compilation unit with deterministic depth-first ordering. No conditional path. All expected-output fixtures are regenerated; `SSR_HYDRATION_SPEC.md` §4 is clarified in the same change set ("unique within one hydration root; the compiler guarantees uniqueness per compilation unit").
- **D5 (Task 12):** Explicit root-level remount recovery is **implemented** (SSR_HYDRATION_SPEC §7/§8 mandate it and require a test).
- **D6 (Tasks 2, 22) — DEFINITIVE:** The stricter rollback sentence that existed only in `SOLARIX_ALL_SPECS.md` ("remove partial inserts, restore the old nodes in order, dispose the pending scope") is **promoted into `DYNAMIC_RANGES_AND_LISTS_SPEC.md` §3** instead of being dropped. The runtime already implements rollback (`commit_range_nodes`), so the contract gains a guarantee instead of losing an exigency — and a new test pins it.

## Review Focus (failure modes most likely to bite)

1. **Element after a dynamic text slot silently binds the wrong node** (F3) — expected: `<p>{x}<b/></p>` updates `b`, not a sibling. Pinned by Task 1 tests (compiler path assertion + browser behavior).
2. **Re-hydrating the same root double-attaches listeners** (M1) — expected: second hydrate attempt fails with a structured error, zero duplicated listeners. Pinned by Task 4 test.
3. **Stale-anchor range failure leaks a live pending scope** (F4) — expected: effects registered during the failed update never fire afterwards. Pinned by Task 2 test.
4. **Duplicate marker names across parent/child fragments break hydration** (M3) — expected: parent and child-component text slots get distinct IDs from the shared counter, and both resolve to their own nodes. Pinned by Task 3 tests (uniqueness assertion + hydration behavior).
5. **Docs drift back after sync** (A1–A13) — expected: README examples compile; ALL_SPECS matches individual specs. Pinned by Tasks 22–23 (README examples are compile-tested in Task 20 fixtures or doctests where applicable).

---

## Phase 1 — Critical correctness

### Task 1: Fix text-slot static path indices (F3)

**Files:**
- Modify: `crates/solarix-compiler/src/lib.rs` (all `child_index` increments, ~lines 536–760)
- Modify: `crates/solarix-dom/src/lib.rs` (`hydration_child_at`, ~lines 1430–1460; verify raw walk ~1406–1416 unchanged)
- Test: `crates/solarix-compiler/tests/compiler.rs`
- Test: `crates/solarix-dom/tests/dom.rs`

**Interfaces:**
- Consumes: emitted static HTML structure — text slot = `<!--tN-->` + `\u{200B}` + `<!--teN-->` (3 nodes); range slot = its anchor markers (count as emitted); component root = its `rs/re` wrap.
- Produces: one internal invariant used by both walkers — **static child paths are physical node offsets in the template HTML**. No public API change.

- [ ] **Step 1: Write the failing compiler test**

```rust
#[test]
fn static_path_counts_text_slot_as_three_physical_nodes() {
    // input: <p>{x}<b class="hi"/></p>
    // assert the generated static path for <b> equals [3] (t=0, ZWSP=1, te=2, b=3)
}
```

- [ ] **Step 2: Run to verify FAIL**

Run: `cargo test -p solarix-compiler static_path_counts`
Expected: FAIL (current codegen emits `[1]`).

- [ ] **Step 3: Write the failing browser test**

In `crates/solarix-dom/tests/dom.rs`:

```rust
#[wasm_bindgen_test]
fn element_after_text_slot_binds_its_own_node() {
    // markup shaped like <p>{x}ab<b/></p> (element AFTER a text slot, same parent)
    // set x -> assert the <b> node's attribute/child updated, and x's text node updated;
    // assert no other element was mutated
}
```

- [ ] **Step 4: Run to verify FAIL**

Run: `wasm-pack test --headless --chrome crates/solarix-dom`
Expected: FAIL (wrong node bound or construction error).

- [ ] **Step 5: Align codegen `child_index` to physical counts**

In `crates/solarix-compiler/src/lib.rs`: enumerate every `child_index += N`; add one helper `fn slot_node_count(...) -> u32` returning the exact number of nodes each slot kind pushes into `builder.html` (text = 3; audit range anchors, component wraps, static elements the same way) and use it at every site. Keep the raw `resolve_path` walk as-is (it already counts physical nodes).

- [ ] **Step 6: Align `hydration_child_at` to the same physical counting**

In `crates/solarix-dom/src/lib.rs`: make `hydration_child_at` advance one index per physical node (t, ZWSP, te = 3) so it agrees with codegen and the raw walk; keep its marker-type validation. If it turns out to be identical to the raw walk after alignment, delete it and call the shared walk (guard with the Task 1 tests).

- [ ] **Step 7: Run both test suites green**

Run: `cargo test -p solarix-compiler` then `wasm-pack test --headless --chrome crates/solarix-dom`
Expected: PASS.

- [ ] **Step 8: Full gate + commit**

Run: `cargo fmt --all -- --check && cargo test --workspace --all-targets && cargo clippy --workspace --all-targets -- -D warnings`
Commit: `fix(compiler): count text slots as 3 physical nodes in static paths`

---

### Task 2: Range failure paths — dispose pending scope + restore on commit failure (F4, D6)

**Files:**
- Modify: `crates/solarix-dom/src/lib.rs` (`range_effect` anchor-validation branches ~:1939–1967; verify `commit_range_nodes` rollback ~:1747–1779)
- Modify: `DYNAMIC_RANGES_AND_LISTS_SPEC.md` §3 (promote the rollback sentence — AGENTS §14 same commit)
- Test: `crates/solarix-dom/tests/dom.rs`

**Interfaces:**
- Consumes: `OwnerScope::dispose(&self) -> Result<(), ScopeDisposeError>` (already exists, `lib.rs:2473`); existing rollback inside `commit_range_nodes`.
- Produces: contract rule from DYNAMIC_RANGES §3.7 / AGENTS §7.3 step 7 holds on **all** failure paths, plus the promoted rule: commit failure after old-content removal → restore old nodes in order, dispose pending scope, report failed update (never claim success).

- [ ] **Step 1: Write the failing tests**

```rust
#[wasm_bindgen_test]
fn stale_anchor_update_disposes_pending_scope() {
    // range render closure registers an effect/cleanup in the pending scope
    // externally detach/reparent the start anchor, trigger the update
    // assert: error reported AND pending-scope effect never fires again,
    // registered cleanup ran exactly once
}

#[wasm_bindgen_test]
fn commit_failure_restores_old_nodes_in_order() {
    // force a commit failure after old-content removal (inject via a test hook
    // or a node whose insertion throws), trigger the update
    // assert: old nodes are back in their original order between the anchors,
    // pending scope disposed (cleanup ran once), update reported as failed,
    // anchors unchanged
}
```

- [ ] **Step 2: Run to verify FAIL**

Run: `wasm-pack test --headless --chrome crates/solarix-dom`
Expected: first test FAILs (cleanup count 0 / effect still live); second test characterizes existing rollback — if it PASSES, keep it as the pin for the promoted spec sentence; if it FAILS, fix `commit_range_nodes` root cause.

- [ ] **Step 3: Fix the three stale-anchor failure branches**

Replace `drop(pending_scope)` with `let _ = pending_scope.dispose();` (record but do not mask the original anchor error) in all stale/detached/order-failure branches of `range_effect`. `ScopeInner` has no `Drop`; disposal must be explicit.

- [ ] **Step 4: Promote the rollback sentence into the normative spec**

In `DYNAMIC_RANGES_AND_LISTS_SPEC.md` §3, amend step 7 / add: "If commit fails after old content removal, restore the previously removed nodes in order, dispose the pending scope, and report a failed update; never claim success." (D6 — this makes the ALL_SPECS copy conform instead of deleting its stricter text.)

- [ ] **Step 5: Green + full gate + commit**

Run: `wasm-pack test --headless --chrome crates/solarix-dom` then the full gate from Task 1 Step 8.
Commit: `fix(dom)+spec: dispose pending range scope on stale anchors; pin commit-failure rollback`

---

### Task 3: Marker-ID uniqueness by construction (M3, D4)

**Files:**
- Modify: `crates/solarix-compiler/src/lib.rs` (thread `next_slot` into `client_fragment` ~:486, component-children fragment ~:759, SSR fragment ~:784 — all builders share one per-compilation-unit counter)
- Modify: `SSR_HYDRATION_SPEC.md` §4 (clarify uniqueness guarantee — same commit)
- Test: `crates/solarix-compiler/tests/compiler.rs`
- Test: `examples/ssr-axum/client/tests/hydration.rs` (or `crates/solarix-dom/tests/dom.rs`)
- Regenerate: all expected-output fixtures asserting marker IDs (compiler string tests, `examples/ssr-axum/server/src/lib.rs:19–28` exact-HTML fixture)

**Interfaces:**
- Consumes: builder structure — each fragment currently starts a fresh `ClientBuilder`/SSR builder with `next_slot = 0`.
- Produces: one invariant — **all marker IDs in one compiled unit are unique**, allocated by a single counter threaded through every builder in depth-first order. Public behavior: hydration lookups unchanged (unique names resolve exactly as before, now also across fragments). `SSR_HYDRATION_SPEC` §4 gains: "IDs are unique within one hydration root; the compiler guarantees uniqueness per compilation unit."

- [ ] **Step 1: Write the failing uniqueness test**

```rust
#[test]
fn marker_ids_are_unique_across_fragments_in_one_unit() {
    // input: parent with own text slot + <Child>{b}</Child> (child template has its own text slot)
    // assert: no marker name (solarix:v1:t*/te*/rs*/re*) appears twice in the combined SSR output
}

#[wasm_bindgen_test] // or hydration example test
fn parent_and_child_text_slots_resolve_independently() {
    // hydrate the same markup; update parent signal -> only parent text node changes;
    // update child signal -> only child text node changes; no HydrationError
}
```

- [ ] **Step 2: Run to verify FAIL** — `cargo test -p solarix-compiler marker_ids_are_unique` → FAIL (duplicate `t0` today).

- [ ] **Step 3: Thread one counter through all fragment builders**

Pass the top-level builder's `next_slot` (by `&mut` or by moving a shared `SlotCounter`) into `client_fragment`, component-children emission, and the SSR twins; allocation stays in DFS source order so determinism holds. Do **not** rely on fragment-root scoping — uniqueness must hold by construction for any nesting shape.

- [ ] **Step 4: Regenerate every affected expected output**

Grep the repo for `solarix:v1:t` / `rs0` / `re0` literals (`crates/solarix-compiler/tests/compiler.rs`, `examples/ssr-axum/server/src/lib.rs`, README/docs examples, `PAGE_TEMPLATE`) and update to the new unique IDs. Task 15 (generated `PAGE_TEMPLATE`) is a **required dependency** — after this task the hardcoded template must be generated, not hand-edited.

- [ ] **Step 5: Amend SSR_HYDRATION_SPEC §4** with the uniqueness guarantee (same commit, AGENTS §14).

- [ ] **Step 6: Green + full gate + commit**

Run: full gate from Task 1 Step 8 + `wasm-pack test --headless --chrome examples/ssr-axum/client`.
Commit: `fix(compiler)+spec: guarantee marker ID uniqueness per compilation unit`

---

### Task 4: Persistent hydrated mark + double-hydration error (M1)

**Files:**
- Modify: `crates/solarix-dom/src/lib.rs` (`hydrate_existing` success path ~:1025–1052, failure path ~:1044–1077)
- Test: `crates/solarix-dom/tests/dom.rs`

**Interfaces:**
- Consumes: existing `HydrationError`/`HydrationDiagnostic` types (`lib.rs:632–711`).
- Produces: `pub fn is_hydrated(root: &Node) -> bool` (reads the mark) and a new structured error variant/message `root already hydrated` on second `hydrate` of the same root. Mark = attribute `data-solarix-hydrated="solarix:v1"` set on the root element only after step 7 succeeds; cleared never (root stays hydrated).

- [ ] **Step 1: Write the failing test**

```rust
#[wasm_bindgen_test]
fn second_hydration_of_same_root_is_rejected() {
    // hydrate a root successfully; call hydrate again on the same root
    // assert Err with "already hydrated" diagnostic; assert listener count unchanged
    // (click still fires exactly once per event)
}
```

Also assert `is_hydrated(root) == true` after success and `false` after a failed hydration.

- [ ] **Step 2: Run to verify FAIL** — `wasm-pack test --headless --chrome crates/solarix-dom` → FAIL (second call currently re-attaches).

- [ ] **Step 3: Implement the mark**

At the top of `hydrate_existing`, reject if mark present; on full success (after activation), set `data-solarix-hydrated="solarix:v1"` on the root element; do not set it on failure. Expose `is_hydrated`. Keep AGENTS §9.4 step 8 satisfied.

- [ ] **Step 4: Green + full gate + commit** — `fix(dom): persist hydrated mark and reject double hydration`

---

### Task 5: Per-item child scope in ranges (M4)

**Files:**
- Modify: `crates/solarix-compiler/src/lib.rs` (generated iterator/range item builder closure, ~:536–600 and the range emission site)
- Test: `crates/solarix-dom/tests/dom.rs`
- Test: `examples/todo-client/tests/generated.rs` (list update after mount)

**Interfaces:**
- Consumes: `OwnerScope::child()` (`dom/src/lib.rs:2339`) already used for components inside ranges (`compiler/src/lib.rs:769`).
- Produces: generated range item code wraps **each iteration** in a child scope via existing `::solarix_dom` scope API (exact helper chosen at implementation: reuse `owner.child()` guard around the item body, same pattern as component items). Spec: DYNAMIC_RANGES §5 "Each item gets a child scope."

- [ ] **Step 1: Write the failing test**

```rust
#[wasm_bindgen_test]
fn each_range_item_runs_in_its_own_child_scope() {
    // list of plain elements with dynamic attrs; register a cleanup per item
    // trigger range replacement; assert cleanups ran exactly once per old item
    // and old item effects no longer update detached nodes (DYNAMIC_RANGES §8)
}
```

Plus an example-level test: mount `todo-client`, mutate the list (add/remove), assert rendered order (covers "no example test for list update after mount").

- [ ] **Step 2: Run to verify FAIL** — `wasm-pack test --headless --chrome crates/solarix-dom` + `wasm-pack test --headless --chrome examples/todo-client` → FAIL.

- [ ] **Step 3: Wrap each emitted item body in a child scope** in the generated range closure (components already get one; extend to plain elements/text items). Build failure at item N must dispose items 0..N via the parent pending scope (already handled) — do not change the failure path.

- [ ] **Step 4: Green + full gate + commit** — `fix(dom): give every range item its own child scope`

---

## Phase 2 — Compiler diagnostics

### Task 6: `<T>::assoc` ambiguity diagnostic + qualified-path tests (F2)

**Files:**
- Modify: `crates/solarix-compiler/src/lib.rs` (`looks_like_qualified_path`, ~:1027–1050)
- Test: `crates/solarix-compiler/tests/compiler.rs`

**Interfaces:**
- Consumes: existing `E-AMBIGUOUS` diagnostic emission (`lib.rs:284–295`).
- Produces: recognition of both `<T as Trait>::item` **and** `<T>::assoc` (angle-bracket qualified path without `as`) as Rust, staying in Rust mode; if the construct still cannot be disambiguated, emit `E-AMBIGUOUS` — never `E-UNTERMINATED_TAG`.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn qualified_path_with_as_stays_rust()     // let v: <Vec<u8> as IntoIterator>::Item = ...;
#[test] fn qualified_path_without_as_stays_rust()  // let x = <u32 as Default>::default(); and <T>::ASSOC form
#[test] fn ambiguous_angle_bracket_emits_E_AMBIGUOUS() // existing E-AMBIGUOUS case still passes
```

- [ ] **Step 2: Run to verify FAIL** — `cargo test -p solarix-compiler qualified_path` → FAIL.

- [ ] **Step 3: Extend the qualified-path recognizer** to handle `<Type>::segment` (balanced `<...>` followed by `::`) in expression-start position; fall back to `E-AMBIGUOUS` when the full form cannot be structurally parsed (COMPILER_SPEC:27).

- [ ] **Step 4: Green + full gate + commit** — `fix(compiler): recognize <T>::assoc paths and emit ambiguity diagnostics`

---

### Task 7: Unsupported expression result categories — exhaustive syntactic list (F1, decision D1)

**Files:**
- Modify: `crates/solarix-compiler/src/parser.rs` or `lib.rs` (slot parsing)
- Modify: `COMPILER_SPEC.md` §7 (replace the bare "unsupported expression result categories" phrase with the enumerated list — AGENTS §14 same commit)
- Test: `crates/solarix-compiler/tests/compiler.rs`

**Interfaces:**
- Consumes: slot parsing (`RustSlot := "{" RustExpression "}"`) and the existing lexer's delimiter/`=` handling.
- Produces: new code `E-UNSUPPORTED_EXPR` with a message naming the category. Diagnosed categories (v0.1.0, exhaustive, syntactic only):
  1. **empty slot** — `{}` (no expression);
  2. **assignment expression at top level** — `{ x = y }` (excluding `==`, `=>`, `>=`, `<=`, `!=` — lexer-level `=` check, not `==`);
  3. **unit-producing block** — last statement ends in `;` with no final expression (`{ let a = 1; }`, `{ foo(); }`);
  4. **items-only block** — top level consists solely of item declarations with no final expression (`{ fn f() {} }`, `{ struct S; }`, `{ use std::fmt; }`).

  Anything not in this list passes through to `rustc` (type-level categories are its job — COMPILER_SPEC:1).

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn empty_slot_is_diagnosed()               // {}             -> E-UNSUPPORTED_EXPR (cat 1)
#[test] fn assignment_slot_is_diagnosed()          // { x = 1 }      -> E-UNSUPPORTED_EXPR (cat 2)
#[test] fn unit_block_slot_is_diagnosed()          // { let a = 1; } -> E-UNSUPPORTED_EXPR (cat 3)
#[test] fn items_only_slot_is_diagnosed()          // { fn f() {} }  -> E-UNSUPPORTED_EXPR (cat 4)
// false-positive guards (must keep compiling):
#[test] fn block_slot_with_markup_is_allowed()     // { let a = 1; <b>{a}</b> }
#[test] fn comparison_slot_is_allowed()            // { a == b }
#[test] fn final_expression_block_is_allowed()     // { let a = 1; a }
#[test] fn match_and_if_else_slots_are_allowed()   // { match x { .. } } / { if c { <a/> } else { <b/> } }
```

- [ ] **Step 2: Run to verify FAIL** — `cargo test -p solarix-compiler unsupported_expr` → FAIL (first four).

- [ ] **Step 3: Implement the four syntactic checks** in slot parsing using the preserved slice + existing lexer (no Rust parser: only the four unambiguous forms are errors; anything ambiguous passes to `rustc`).

- [ ] **Step 4: Amend COMPILER_SPEC §7 in the same commit** — after "unsupported expression result categories", write the four categories verbatim as numbered above, ending with "(type-level result categories are validated by `rustc` per §1)".

- [ ] **Step 5: Spec-mirroring guard test** — `expression_categories_match_spec`: asserts exactly the four categories diagnose and the guard forms compile, so code and COMPILER_SPEC cannot drift silently.

- [ ] **Step 6: Green + full gate + commit** — `feat(compiler)+spec: diagnose unsupported expression result categories`

---

### Task 8: Diagnose `rsx!` macro usage (M9)

**Files:**
- Modify: `crates/solarix-compiler/src/lib.rs` (Rust-mode token handling ~:362–367)
- Test: `crates/solarix-compiler/tests/compiler.rs`

**Interfaces:**
- Produces: new code `E-RSX_MACRO` — "rsx! macro syntax is not supported in v0.1.0; write JSX-like markup directly" when identifier `rsx` is followed by `!` and `{`.

- [ ] **Step 1: Failing test** — `rsx_macro_invocation_is_diagnosed`: input `rsx! { <div/> }` → compile error `E-RSX_MACRO`.
- [ ] **Step 2: Run to verify FAIL** — `cargo test -p solarix-compiler rsx_macro` → FAIL.
- [ ] **Step 3: Implement** the two-token lookahead in Rust mode.
- [ ] **Step 4: Green + full gate + commit** — `feat(compiler): diagnose rsx! macro syntax`

---

### Task 9: Parser diagnostics polish — void message, attr escapes, dead code (M7, D3)

**Files:**
- Modify: `crates/solarix-compiler/src/parser.rs` (`E-VOID_CHILDREN` message ~:604; `parse_attr` quoted value ~:432; dead code in `parse_tag_name` ~:275–299)
- Test: `crates/solarix-compiler/tests/compiler.rs`

**Interfaces:**
- Produces: (a) `E-VOID_CHILDREN` message that says void elements cannot have children (e.g. `void element <input> cannot have children (note: content following a void element belongs to the parent)`); (b) `\"` and `\\` handled inside quoted attribute values; (c) `parse_tag_name` dead branch removed. `<br>text` keeps sibling semantics (D3) — add a compile-pass test documenting it.

- [ ] **Step 1: Failing tests** — `void_children_message_names_the_void_rule`, `quoted_attr_value_handles_escaped_quote`, `content_after_void_element_is_sibling` (compile-pass).
- [ ] **Step 2: Run to verify FAIL** — `cargo test -p solarix-compiler void_children quoted_attr` → FAIL (first two).
- [ ] **Step 3: Implement** the three fixes.
- [ ] **Step 4: Green + full gate + commit** — `fix(compiler): clearer void-children diagnostic, attr escapes, dead code removal`

---

### Task 10: Source excerpt in diagnostics (PLAN:484)

**Files:**
- Modify: `crates/solarix-compiler/src/lib.rs` (`Diagnostic` Display ~:98–106) and/or `main.rs` (~:83–85)
- Test: `crates/solarix-compiler/tests/compiler.rs`

**Interfaces:**
- Produces: after the `file:line:column: error[CODE]: msg` line, emit the source line plus a caret under `offset..offset+len` when `offset`/`len` are present. CLI prints the same via `Display`.

- [ ] **Step 1: Failing test** — `diagnostic_includes_source_excerpt_and_caret`: a mismatched-tag fixture asserts excerpt line and caret column in the rendered message.
- [ ] **Step 2: Run to verify FAIL** → FAIL.
- [ ] **Step 3: Implement** excerpt rendering in `Display` (slice source line by offset; guard out-of-bounds).
- [ ] **Step 4: Green + full gate + commit** — `feat(compiler): include source excerpt in diagnostics`

---

## Phase 3 — Hydration & runtime completeness

### Task 11: Single-traversal marker index for generated hydration (M2)

**Files:**
- Modify: `crates/solarix-dom/src/lib.rs` (preflight/validate walk ~:1113–1259; `find_marker` ~:568–617; hydration state in `HYDRATION_ROOT` ~:921–969)
- Test: `crates/solarix-dom/tests/dom.rs`

**Interfaces:**
- Consumes: existing preflight walk (`validate_template_against_root` / `compare_hydration_node`).
- Produces: during the preflight walk, populate `marker_index: HashMap<String, Node>` stored alongside the hydration target; `find_marker(&root, name)` consults the index first (O(1)), falling back to a DOM walk only when no index is active. Index is lookup-only — never iterated for output (determinism safe).

- [ ] **Step 1: Failing/characterizing test** — `hydration_resolves_all_markers_via_single_index`: hydrate a template with nested components + text + range markers; assert every handle resolved and the always-compiled counter `::solarix_dom::hydration_full_walk_count()` (a `pub fn` incremented on every full-tree `find_marker` walk — integration tests cannot see `#[cfg(test)]` items, so it must be compiled unconditionally) did not increase during hydration (0 full walks).
- [ ] **Step 2: Run to verify FAIL** → FAIL (walks > 0).
- [ ] **Step 3: Build the index in the preflight walk** and make `find_marker` index-first. AGENTS §9.4 step 3 / SSR_HYDRATION §5.3 now hold literally.
- [ ] **Step 4: Green + full gate + commit** — `perf(dom): resolve hydration markers from a single-walk index`

---

### Task 12: Explicit root-level remount recovery (M, decision D5)

**Files:**
- Modify: `crates/solarix-dom/src/lib.rs` (new public API near hydration entry ~:1044–1100)
- Test: `crates/solarix-dom/tests/dom.rs`

**Interfaces:**
- Consumes: existing failure path that disposes partial hydration resources (`lib.rs:1044–1077`), `OwnerScope` activation.
- Produces:

```rust
pub struct RemountReport { pub hydration_abandoned: bool } // always true on success
pub fn remount_after_hydration_failure(
    container: &web_sys::Element,       // the failed root container
    mount: impl FnOnce(),               // caller's client-side mount for the same content
) -> Result<RemountReport, JsValue>;    // clears ONLY container contents, runs mount once
```

Implements SSR_HYDRATION §7: dispose partial resources (already done by the failure path), replace only the root container's contents, mount once, report abandonment. No silent patching.

- [ ] **Step 1: Failing test** — `explicit_remount_recovers_from_hydration_failure`: corrupt a marker → hydration fails (root unhydrated, 0 listeners) → call `remount_after_hydration_failure` → assert: container has exactly one copy of the tree, listeners work (click increments once), `report.hydration_abandoned == true`, `is_hydrated` semantics documented (root is client-mounted, not hydrated).
- [ ] **Step 2: Run to verify FAIL** → FAIL (function missing).
- [ ] **Step 3: Implement** per signature; it must verify the container is the failed/unhydrated root (reject if mark present).
- [ ] **Step 4: Green + full gate + commit** — `feat(dom): explicit root-level remount recovery after hydration failure`

---

### Task 13: Run scope cleanups on drop (M6)

**Files:**
- Modify: `crates/solarix-dom/src/lib.rs` (`ScopeInner` ~:2246 — add `impl Drop`)
- Test: `crates/solarix-dom/tests/dom.rs` (native-runnable portion; wrap in `catch_unwind`)

**Interfaces:**
- Consumes: `cleanups: Vec<Box<dyn FnOnce()>>`, `disposed` flag, `dispose()` (`:2473`).
- Produces: `impl Drop for ScopeInner` — if not `disposed`, mark disposed and drain `cleanups` best-effort (each in `catch_unwind`, first error recorded, remaining still run — same policy as `dispose()`). Idempotent with explicit `dispose()` (drain-once semantics). AGENTS §10: construction panic disposes registered resources.

- [ ] **Step 1: Write the failing native tests**

```rust
#[test]
fn scope_drop_without_dispose_runs_cleanups_once() {
    // create a bare OwnerScope via the registration API (no document/DOM required:
    // scope + cleanup registration are DOM-independent), register a cleanup,
    // drop the last handle WITHOUT calling dispose()
    // assert: cleanup ran exactly once; a later dispose() is a no-op (idempotent)
}

#[test]
fn construction_panic_unwinding_runs_registered_cleanups() {
    // same setup, then panic inside the construction closure;
    // catch_unwind, assert cleanup ran exactly once
}
```

If scope construction turns out to require a document, run the second test under `wasm-pack test` with `catch_unwind` (valid while the crate builds with `panic=unwind` — verify the profile before choosing; if `panic=abort`, the first test alone pins the Drop contract and the panic path follows unwind-drops-the-Rc semantics).

- [ ] **Step 2: Run to verify FAIL** — `cargo test -p solarix-dom scope_drop` → FAIL (cleanups dropped unexecuted).
- [ ] **Step 3: Implement `Drop for ScopeInner`** with drain-once semantics sharing the cleanup loop with `dispose()` (extract a private `run_cleanups(&mut self)` used by both — code shared, not duplicated).
- [ ] **Step 4: Green + full gate + commit** — `fix(dom): execute scope cleanups on drop during construction panics`

---

### Task 14: Share client/SSR codegen traversal (M5)

**Files:**
- Modify: `crates/solarix-compiler/src/lib.rs` (`client_emit_nodes` ~:513–603, `ssr_emit_nodes` ~:801–859 and their callers)
- Test: `crates/solarix-compiler/tests/compiler.rs` (existing parity tests must stay green; add richer parity test)

**Interfaces:**
- Consumes: existing `SlotKind`, `next_slot` (now the single per-compilation-unit counter from Task 3 — the refactor must NOT reintroduce per-fragment counters), AST.
- Produces: one traversal function parameterized by target (`enum Target { Client, Ssr }`) emitting target-specific fragments through small per-target hooks (marker text vs handle resolution). Slot-ID allocation lives in ONE place, preserving Task 3's uniqueness guarantee. Public output byte-identical for existing fixtures (determinism test pins this).

- [ ] **Step 1: Characterizing test** — `client_and_ssr_ids_match_on_rich_input`: a fixture with nested components, conditionals, lists, text slots → extract all marker/ID sequences from client and SSR output, assert equal sequences (systematic parity, replacing spot checks).
- [ ] **Step 2: Run to verify PASS (characterize)** — must pass before refactor (current code is parity-correct). If it FAILS, stop and report — that is a latent M3-family bug, fix first.
- [ ] **Step 3: Refactor** to single traversal + per-target hooks; re-run the parity test and full compiler suite — all existing output assertions unchanged.
- [ ] **Step 4: Green + full gate + commit** — `refactor(compiler): single shared client/SSR traversal with slot-ID allocation in one place`

---

### Task 15: Build-time verification of the hardcoded hydration template (M5)

**Files:**
- Modify: `examples/ssr-axum/client/build.rs`
- (no test file change; the build itself is the check)

**Interfaces:**
- Consumes: `solarix-compiler` as a build-dependency (already used to generate `page_client.rs`/`page_ssr.rs`) and `PAGE_TEMPLATE` in `examples/ssr-axum/client/src/lib.rs:5–6`.
- Produces: `build.rs` regenerates SSR HTML for the example page and `compile_error!`s (or fails the build) if `PAGE_TEMPLATE` differs — drift caught at compile time, not only in browser runs.

- [ ] **Step 1: Verify current state** — run `cargo build --manifest-path examples/ssr-axum/client/Cargo.toml`; template currently matches (characterize).
- [ ] **Step 2: Implement comparison in build.rs** — generate expected HTML, compare against the literal (read `src/lib.rs` and extract, or move the literal into `build.rs`-emitted `const` — prefer generating `PAGE_TEMPLATE` from the compiler output directly, deleting the hardcoded copy).
- [ ] **Step 3: Prove it catches drift** — temporarily perturb the expected HTML locally, confirm build fails, revert.
- [ ] **Step 4: Green + full gate + commit** — `build(ssr-axum): generate PAGE_TEMPLATE from compiler output`

---

## Phase 4 — Reactivity & scheduler

### Task 16: WASM scheduler tests + CI step (M10)

**Files:**
- Create: `crates/solarix-reactivity/tests/wasm_scheduler.rs` (or `src/wasm_tests.rs` module)
- Modify: `crates/solarix-reactivity/Cargo.toml` (dev-dependency `wasm-bindgen-test`)
- Modify: `.github/workflows/ci.yml` (new step after browser runtime tests)

**Interfaces:**
- Consumes: `queueMicrotask` adapter (`lib.rs:733–780`), `flush_pending`, `pending_count`.
- Produces: browser-run tests for: (a) writes schedule at most one pending microtask (N writes → 1 flush); (b) write during wasm flush does not schedule a nested microtask; (c) panic policy on wasm follows SCHEDULER_SPEC (cleanup then documented behavior — no `catch_unwind` recovery advertised).

- [ ] **Step 1: Write the failing wasm tests** with the three assertions above using `wasm_bindgen_test` and awaiting a microtask turn (`js_sys` Promise resolution) instead of timers.
- [ ] **Step 2: Run natively → not run; run via** `wasm-pack test --headless --chrome crates/solarix-reactivity` → FAIL (tests missing / behavior unproven).
- [ ] **Step 3: Fix adapter bugs if any surface** (test-first: only change `lib.rs` if a test proves misbehavior).
- [ ] **Step 4: Add CI step** `wasm-pack test --headless --chrome crates/solarix-reactivity` to `.github/workflows/ci.yml`.
- [ ] **Step 5: Green locally + full gate + commit** — `test(reactivity): browser tests for wasm microtask scheduler`

---

### Task 17: Weak-ref compaction, FIFO robustness, nested-flush tests (reactivity gaps)

**Files:**
- Test: `crates/solarix-reactivity/src/lib.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Produces: three new tests, no code change expected (if one fails, fix the root cause in `lib.rs`):
  1. `dead_weak_subscribers_are_compacted_on_notify` — drop an effect handle, write signal, assert subscriber list shrinks (expose count via test-only accessor if needed).
  2. `fifo_order_survives_dead_queue_entries` — queue A(disposed), B, C → flush → assert B before C run in first-invalidation order.
  3. `write_during_outer_effect_initial_run_flushes_nested` — signal written during another effect's initial run triggers a deterministic nested flush with correct ordering (documents the auto-flush edge from the audit).

- [ ] **Step 1: Write the three tests.**
- [ ] **Step 2: Run** `cargo test -p solarix-reactivity` → fix any red (root cause in `lib.rs`, not the assertions).
- [ ] **Step 3: Green + full gate + commit** — `test(reactivity): weak compaction, FIFO with dead entries, nested auto-flush`

---

### Task 18: Reactivity/scheduler spec clarifications (M10 + audit notes)

**Files:**
- Modify: `REACTIVITY_SPEC.md` (update() borrow rule; document `create_effect_deferred`, `EffectHandle::activate`, `prime`; `Memo::get` invariant)
- Modify: `SCHEDULER_SPEC.md` (budget-exceeded behavior: effects stay queued, next flush re-panics until disposed; cross-effect nested native flush documented)
- Modify: `crates/solarix-reactivity/src/lib.rs` (doc comments only: `Memo::get` `.expect` marked as internal invariant per AGENTS §12.5)

**Interfaces:**
- Produces: doc text only. REACTIVITY_SPEC update() sentence becomes: "The `update` closure runs while the value borrow is held (inherent to `FnOnce(&mut T)`); the mutable borrow is released before subscribers are notified. Recursive same-signal reads/writes from inside the closure are a borrow error."

- [ ] **Step 1: Apply the three spec/doc edits** (each cites the code line it documents).
- [ ] **Step 2: Cross-check** the edits against `SOLARIX_ALL_SPECS.md` — note them for Task 22's sync (do not edit ALL_SPECS here).
- [ ] **Step 3: Commit** — `docs(reactivity): clarify update borrow rule, public additions, panic budget behavior`

---

## Phase 5 — Events

### Task 19: Listener descriptor fields + passive/prevent-default rejection (V3)

**Files:**
- Modify: `crates/solarix-dom/src/lib.rs` (`EventListenerOptions` ~:2024–2032, `add_event_listener_with_options` ~:2146–2194)
- Test: `crates/solarix-dom/tests/dom.rs`
- Note: `EVENTS_SPEC.md` already mandates this (§2 descriptor fields, §4 rejection) — no spec change.

**Interfaces:**
- Produces: `EventListenerOptions` gains `pub prevent_default: bool` and `pub stop_propagation: bool` (both default `false`); `add_event_listener_with_options` returns `Err(JsValue)` when `passive && prevent_default` (EVENTS_SPEC §4: "reject an incompatible passive + prevent-default configuration"). Codegen/public `.rsx` syntax unchanged (modifiers remain rejected at parse time).

- [ ] **Step 1: Failing tests** — `passive_with_prevent_default_is_rejected` (assert Err), `listener_options_defaults_are_false` (all four fields), `stop_immediate_propagation_stops_later_same_target_listener` (EVENTS_SPEC §6 — may already pass; assert it explicitly).
- [ ] **Step 2: Run to verify FAIL** — `wasm-pack test --headless --chrome crates/solarix-dom` → FAIL for first two.
- [ ] **Step 3: Implement** fields + validation at registration (before touching the DOM — no listener attached on rejection).
- [ ] **Step 4: Green + full gate + commit** — `feat(dom): listener descriptor fields with passive+prevent-default rejection`

---

## Phase 6 — Missing test sweep (§13 release gates)

### Task 20: Compile-pass fixtures for client and SSR targets

**Files:**
- Create: `crates/solarix-compiler/tests/fixtures/pass_client/*.rsx` and `pass_ssr/*.rsx` (element-after-text-slot, nested components, conditional, list, `<T as Trait>` form, block slot)
- Modify: `crates/solarix-compiler/tests/compiler.rs` (fixture runner — reuse the existing rustc shell-out pattern from `:221–254` for both targets)

**Interfaces:**
- Produces: every pass fixture compiles generated `.rs` with `rustc` for the client shape (against `solarix-dom`) and SSR shape (against `solarix-ssr`); the run asserts exit status 0 with diagnostics printed on failure.

- [ ] **Step 1: Write fixtures + runner** for at least: `element_after_text_slot`, `nested_components`, `conditional_slot`, `list_slot`, `block_slot_with_let`, `qualified_path_as_trait`.
- [ ] **Step 2: Run** `cargo test -p solarix-compiler --test compiler` → fix fixture or generator until green (these are compile-pass — a red means a real codegen bug; stop and report if one appears that isn't already covered).
- [ ] **Step 3: Full gate + commit** — `test(compiler): compile-pass fixtures for client and SSR targets`

---

### Task 21: Remaining §13 test gaps

**Files:**
- Test: `crates/solarix-ssr/src/lib.rs` (unit tests)
- Test: `crates/solarix-dom/tests/dom.rs`
- Test: `crates/solarix-compiler/tests/compiler.rs`

**Interfaces:**
- Produces: six tests, each already mandated by a spec line:
  1. `state_serialization_failure_is_explicit` — register an unsupported value, assert `Err` (SSR_HYDRATION §3).
  2. `ssr_render_is_deterministic_across_runs` — render twice, byte-equal (SSR_HYDRATION §2).
  3. `svg_namespace_mismatch_is_rejected` — wrong-namespace node fails validation (SSR_HYDRATION §6 taxonomy).
  4. `c_string_literal_stays_inert_in_scanner` — `c"..."` in a slot source doesn't break scanning (COMPILER_SPEC §4).
  5. `unterminated_attr_and_comment_codes_are_asserted` — `E-UNTERMINATED_ATTR`, `E-INVALID_ATTR`, `E-UNTERMINATED_COMMENT` each asserted once (COMPILER_SPEC §7).
  6. `marker_parity_is_runtime_verified` — SSR output hydrated in browser preserves node identity for text/range/component slots (SSR_HYDRATION §8; complements Task 14's string-level parity).

- [ ] **Step 1: Write all six tests.**
- [ ] **Step 2: Run** the relevant suites (`cargo test -p solarix-ssr -p solarix-compiler`, `wasm-pack test --headless --chrome crates/solarix-dom`) → fix root causes if any is red (report which).
- [ ] **Step 3: Green + full gate + commit** — `test: close remaining §13 release-gate gaps`

---

## Phase 7 — Documentation & contract sync

### Task 22: Regenerate `SOLARIX_ALL_SPECS.md` (A1–A5)

> **Order:** run **after Task 23** — the embedded README copy must be the fixed one.

**Files:**
- Modify: `SOLARIX_ALL_SPECS.md`

**Interfaces:**
- Produces: consolidated copy byte-consistent with current individual specs. Required sync points (from audit): ADDENDUM §1.7 panic policy + release-gate bullet; `DOM_RUNTIME_SPEC` §7 typed-properties mapping + `handle_result` staging rule; `DYNAMIC_RANGES` — the rollback sentence ("remove partial inserts, restore the old nodes in order, dispose the pending scope") is **kept**, because Task 2 promoted it into the normative spec (D6) — verify both now match verbatim; `SSR_HYDRATION` marker `tN/teN` detail, state envelope shape, client API names, `TrustedHtml` qualifier, plus Task 3's uniqueness guarantee; `REACTIVITY_SPEC` native/WASM panic qualifier (+ Task 18 clarifications); `MEMORY_LIFECYCLE` `DomNode::dispose/unmount` + weak-range rule + §8 test list; `EVENTS_SPEC` `stopImmediatePropagation` test; `SCHEDULER_SPEC` current wording (+ Task 18); embedded README replaced with current README (post-Task-23 version).

- [ ] **Step 1: Rebuild the consolidated doc** from the individual specs + ADDENDUM (section order per the current file's structure).
- [ ] **Step 2: Diff-check** each of the 10 individual specs + ADDENDUM against the copy — every normative sentence present, none contradicted.
- [ ] **Step 3: Commit** — `docs: regenerate SOLARIX_ALL_SPECS from current specs`

---

### Task 23: README examples must compile (A6)

**Files:**
- Modify: `README.md` (`:77`, `:95`, `:97` and any sibling examples)

**Interfaces:**
- Produces: `{count}` examples use `count.get()` (or `format!` with `.get()`); event example uses explicit fallible target access matching `examples/form.rsx` style (`EVENTS_SPEC:25`). Questionnaire:424 satisfied.

- [ ] **Step 1: Fix the examples** in README to match the working patterns in `examples/counter-client/src/counter.rsx` and `examples/form.rsx`.
- [ ] **Step 2: Verify** — extract each README Rust snippet that claims to compile and check it against the real API (if a doctest harness exists use it; otherwise manual cross-check against the example sources, noting the method in the commit).
- [ ] **Step 3: Commit** — `docs: make README examples compile against v0.1.0`

---

### Task 24: `IMPLEMENTATION_PLAN.md` corrections (A7–A10)

**Files:**
- Modify: `IMPLEMENTATION_PLAN.md`

**Interfaces:**
- Produces: (1) line ~64 — remove/mark superseded "component calls through Rust expressions inside markup slots" per ADDENDUM:19 and AGENTS §4.1; (2) line ~9 — replace the precedence claim with the AGENTS §2 hierarchy; (3) lines ~112–120 — update repo layout to actual `examples/{counter-client,counter-ssr,todo-client,form-client,ssr-axum}` + `crates/*/tests`; (4) line ~675 — remove the unauthorized dev/prod hydration split (strict failure is the single default, AGENTS §9.4).

- [ ] **Step 1: Apply the four edits.**
- [ ] **Step 2: Grep the plan** for other claims contradicting AGENTS/ADDENDUM (keywords: "precedence", "production", "component calls") and fix any found.
- [ ] **Step 3: Commit** — `docs: align IMPLEMENTATION_PLAN with AGENTS and ADDENDUM`

---

### Task 25: Contract clarifications bundle (A12, A13, M8)

**Files:**
- Modify: `IMPLEMENTATION_CONTRACT_ADDENDUM.md` (repeated-children sentence) + `COMPONENT_MODEL_SPEC.md` (:66) — harmonized wording
- Modify: `COMPILER_SPEC.md` §3 (document the expression-start whitelist — the actual list lives in `crates/solarix-compiler/src/lib.rs:255,363–419`)
- Modify: `crates/solarix-dom/src/lib.rs` (~:1021–1037) + `IMPLEMENTATION_CONTRACT_ADDENDUM.md` §1.7 cross-reference

**Interfaces:**
- Produces: (a) one repeated-children rule: v0.1.0 has **no** repeated-consumption mechanism; a consumer may build separate `Children` values explicitly — both docs say this identically; (b) COMPILER_SPEC §3 gains the enumerated whitelist (keywords/preceding tokens: `return`, `else`, `if`, and after `{ ( [ ; , = => |`), marked as normative and kept in sync with code; (c) the wasm `catch_unwind → Err(JsValue)` site aligns with ADDENDUM §1.7: cleanup then `resume_unwind` on wasm32 (no panic-recovery advertisement), with recoverable errors returned as `Result` before activation — add a native test asserting the original panic propagates after cleanup.

- [ ] **Step 1: Harmonize the repeated-children wording** in both docs (identical sentence).
- [ ] **Step 2: Write the whitelist section** in COMPILER_SPEC §3 from the code, with a test in `crates/solarix-compiler/tests/compiler.rs` (`expression_start_whitelist_matches_spec`) asserting each documented position accepts markup.
- [ ] **Step 3: Fix the catch_unwind site** + native test `hydration_activation_panic_propagates_after_cleanup`.
- [ ] **Step 4: Green + full gate + commit** — `docs+fix: contract clarifications (children, whitelist, wasm panic policy)`

---

### Task 26: Release record (A11, decision D2)

**Files:**
- Possibly: git tag only; or `RELEASE_NOTES.md`

**Interfaces:**
- Produces (preferred): annotated tag `v0.1.0` on the final remediation commit, pushed — satisfies IMPLEMENTATION_PLAN M4 exit criterion and makes RELEASE_NOTES:1 accurate. Fallback: reword RELEASE_NOTES:1 to "prepared for release".

- [ ] **Step 1: After all tasks merge**, confirm final CI green on the branch.
- [ ] **Step 2: Create and push the tag** `git tag -a v0.1.0 -m "Solarix v0.1.0" && git push origin v0.1.0` (or apply the fallback rewording).
- [ ] **Step 3: Verify** `git tag -l` shows `v0.1.0`.

---

## Final validation (after all tasks)

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo test --workspace --all-targets`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo check --workspace --target wasm32-unknown-unknown`
- [ ] `cargo clippy --workspace --all-targets --target wasm32-unknown-unknown -- -D warnings`
- [ ] `wasm-pack test --headless --chrome crates/solarix-dom`
- [ ] `wasm-pack test --headless --chrome crates/solarix-reactivity` (new, Task 16)
- [ ] `wasm-pack test --headless --chrome examples/counter-client` / `todo-client` / `form-client` / `ssr-axum/client`
- [ ] `cargo test --manifest-path examples/counter-ssr/Cargo.toml`
- [ ] `cargo test --manifest-path examples/ssr-axum/Cargo.toml --workspace`
- [ ] Push and confirm the GitHub Actions run is green end-to-end.

---

## Ripple effects of the three definitive upgrades (examined for conformity)

**D4 — marker uniqueness by construction:**
- All expected-output fixtures change (new unique IDs): compiler string tests, `examples/ssr-axum/server` exact-HTML test, `PAGE_TEMPLATE` (Task 15 becomes a hard dependency of Task 3 — order: 1 → 3 → 15), README/docs examples containing marker literals (grep step in Task 3 Step 4).
- Task 14's shared-traversal refactor explicitly forbids reintroducing per-fragment counters (noted in its Interfaces).
- Task 1's path-index changes and Task 3's ID changes both regenerate compiler fixtures — run Task 1 first; Task 3's regeneration covers both.
- Client hydration is unaffected behaviorally: unique names resolve exactly as before; `find_marker` scoping needs no change.
- **AGENTS §9.3** ("scoped to the root", "deterministic, sequential, depth-first") is satisfied by the stronger guarantee — no AGENTS edit needed; **SSR_HYDRATION §4** gets the clarifying sentence (Task 3 Step 5).

**D1 — exhaustive syntactic categories:**
- The check applies to **child slots only**; attribute/prop values are not expression-result positions and stay rustc's job (COMPILER_SPEC §5 separates the validation paths) — stated in the §7 amendment.
- False-positive surface is the real risk: the four guard tests (block-with-`let`, comparison, final-expression block, `match`/`if-else`) pin the boundary so the check can never reject valid markup-producing blocks.
- **AGENTS §5.3** already mandates "unsupported expression categories" as a minimum diagnostic — no AGENTS edit; COMPILER_SPEC §7 gets the enumeration (Task 7 Step 4) plus the spec-mirroring drift guard (Step 5).

**D6 — rollback promoted to normative spec:**
- **AGENTS §7.3** lists the replacement transaction and requires dispose+keep-old on *preparation* failure; it is silent (not contradictory) on commit failure after removal — no AGENTS edit needed.
- The code already implements the rollback (`commit_range_nodes`), so this is a spec promotion + pinning test, not a behavior change; if the new Task 2 test reveals rollback is incomplete, fix the root cause in `commit_range_nodes` before amending the spec.
- Task 22's sync now **keeps** the sentence in ALL_SPECS and verifies verbatim match with the normative spec — nothing is deleted to make a discrepancy disappear.

---

## Traceability (audit finding → task)

| Finding | Task | Finding | Task |
|---|---|---|---|
| F1 unsupported expr categories | 7 | M7 void message | 9 |
| F2 `<T>::assoc` ambiguity | 6 | M8 whitelist doc | 25 |
| F3 text-slot path off-by-2 | 1 | M9 `rsx!` diagnosis | 8 |
| F4 stale-anchor pending scope | 2 | M10 API/WASM tests | 16, 17, 18 |
| M1 double hydration | 4 | A1–A5 ALL_SPECS drift | 22 |
| M2 single-walk hydration | 11 | A6 README compile | 23 |
| M3 marker ID collisions | 3 | A7–A10 PLAN fixes | 24 |
| M4 per-item scope | 5 | A11 tag/release | 26 |
| M5 shared traversal + template check | 14, 15 | A12 children wording | 25 |
| M6 ScopeInner Drop | 13 | A13 catch_unwind | 25 |
| A3 stricter rollback sentence | 2, 22 (promoted to normative spec, not dropped) | §13 missing tests (compile-pass, E-codes, C-string, state failure, SVG, determinism, runtime marker parity, list update, stopImmediatePropagation) | 20, 21, 19, 5, 6 |
| Events V3 options | 19 | | |
