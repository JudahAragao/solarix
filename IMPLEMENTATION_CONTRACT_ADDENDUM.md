# Implementation Contract Addendum

**Version:** 0.2.0 development contract · **Status:** Normative extension of the frozen v0.1.0 runtime contract

## 1. Conflicts resolved

The existing plan/questionnaire establishes the architecture but leaves some operational behavior open. This addendum resolves the following without changing the product direction.

### 1.1 Public component syntax

The public syntax is JSX-like:

```rust
<Button disabled={props.disabled} primary={props.primary}>
    {props.label}
</Button>
```

Users MUST NOT write `Button(ButtonProps { ... })` as the public call-site syntax. That form is generated Rust only. Any plan/checklist wording suggesting component invocation through Rust expressions is superseded by this rule. Rust expressions remain valid inside `{...}` slots.

### 1.2 Props evaluation and ownership

Each prop expression MUST be evaluated exactly once, in source order. Non-`Copy` values move according to Rust rules. The compiler MUST NOT insert implicit `.clone()` calls, duplicate expressions, or hide ownership errors.

### 1.3 Children

`Children` is an owned, target-aware, one-shot rendering payload. It is not a VDOM and MUST NOT have unconditional `Clone`. Rendering consumes it once. v0.1.0 has no repeated-consumption mechanism; a consumer may render separate child payloads only by explicitly creating separate supported values.

### 1.4 Dynamic ranges

Every dynamic range has stable start/end anchors. Replacement removes only nodes between those anchors, preserves the anchors, inserts new output before the end anchor, and disposes the old range's resources. A range MUST NOT be rediscovered using stale child indexes or positional sibling assumptions.

### 1.5 Lifecycle

Each component instance owns a cleanup scope. Effects, listeners, nested components, and dynamic ranges register with it. Parent disposal recursively disposes descendants. If automatic ownership cannot be implemented, it must be explicitly marked incomplete; Solarix must not claim automatic cleanup.

### 1.6 Hydration

Hydration is strict by default. Validate markers, node kinds, element names, order, and range boundaries before attaching effects/listeners. Never clone a second tree or silently repair arbitrary DOM. Optional recovery is root-level client remount, explicitly configured and reported.

### 1.7 Panic policy

Native builds use `panic = "unwind"`. Owner guards and cleanup paths are tested
under native panic, and the panic remains observable. The browser target
`wasm32-unknown-unknown` cannot recover an arbitrary Rust panic: the runtime
must not advertise `catch_unwind` as a browser recovery mechanism. Recoverable
DOM, range and hydration failures use explicit `Result`/`JsValue` values, and
the hydration transaction disposes staged resources before returning the first
failure. The release profile is not `panic = "abort"`; this preserves native
cleanup while making the WASM limitation explicit. The hydration activation
boundary follows this policy: native activation panics remain observable after
cleanup, while `wasm32-unknown-unknown` cleans up and resumes the panic.
Recoverable client failures must be returned as `Result`/`JsValue` before
activation.

## 2. Fixed v0.1.0 invariants

1. `.rsx` -> `.rs`; `rustc` remains the Rust compiler.
2. Two targets: client DOM and native SSR.
3. No Virtual DOM or tree diff.
4. Components execute once per instance.
5. Effects update exact text/attribute/property slots or bounded ranges.
6. Static nodes remain stable during ordinary updates.
7. Lists replace their entire range; no keyed reconciliation.
8. Every effect/listener/range belongs to an owner scope.
9. SSR and client share AST traversal, slot IDs, and marker semantics.
10. Hydration reuses existing DOM and reports mismatches.

## 3. Additional release gates

- Parser ambiguity fixtures for `<`, generics, turbofish, closures, macros, strings, comments, and lifetimes.
- Compile-fail tests for moved/reused props and duplicate `Children` consumption.
- Re-entrant effect and writes-during-flush tests.
- DOM identity tests proving effects never retarget siblings.
- Range tests proving anchors survive and old listeners/effects are disposed.
- Event capture/bubble/cancellation/cleanup tests.
- SSR/client marker parity and deterministic output tests.
- Hydration tests for missing, duplicate, reordered, wrong-kind, and extra nodes.
- Failed hydration must not leave active listeners or duplicate DOM.
- Native panic cleanup and recoverable WASM construction-error cleanup are both tested; arbitrary WASM Rust panic recovery is not promised.

Any MUST-level change requires updating the relevant spec, plan, questionnaire, examples, and tests in one change set.

## 3. v0.2.0 development workflow

The v0.2.0 branch adds a development workflow without changing the v0.1.0
rendering architecture. `DEV_SERVER_SPEC.md` is normative for the host
development process, watcher, browser diagnostics, reload, and root-level hot
replacement.

The following rules are fixed for v0.2.0:

1. `cargo run` in the application scaffold starts a host-side development
   server; it does not attempt to execute WASM as a native binary.
2. The same `.rsx` source is compiled for native SSR and the WASM client by
   the same compiler generation.
3. A failed build never replaces the last known-good generation with partial
   assets.
4. Diagnostics are structured, source-located where possible, and visible in
   both the terminal and a development-only browser overlay.
5. Reload and hot replacement dispose the old root scope before activating the
   new generation. No stale listener, effect, range, callback, or WASM bridge
   may remain active.
6. v0.2.0 hot replacement is root-scoped. It does not promise component
   identity, keyed item identity, or automatic preservation of arbitrary
   signals and props.
7. Development endpoints and diagnostics are excluded from production builds
   and bind to loopback by default.

The package release remains `0.1.0` until the implementation, tests, and
release gates for the new contract pass. A versioned `0.2.0-alpha` release is
the first appropriate publication for the development workflow.
