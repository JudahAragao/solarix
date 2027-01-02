# SSR and Hydration Specification

## 1. Guarantee

The same supported `.rsx` source compiles to client DOM and native SSR. The guarantee is structural equivalence for the documented shared subset, not identical runtime types.

Both backends consume the same AST/slot manifest and share element/attribute rules, escaping semantics, traversal order, slot IDs/kinds, range boundaries, and deterministic component invocation order.

## 2. Determinism

Hydratable output must not depend on independently generated random values, independent current-time reads, nondeterministic map iteration, environment branches that change structure, or unregistered server-only state. Environment-specific regions must be explicitly client-only or outside the hydration guarantee.

## 3. Escaping and state

Use context-appropriate escaping for text (`&`, `<`, `>`), quoted attributes (`&`, `<`, `>`, `"`, `'`), and JSON script payloads. Escape closing-script sequences safely. Never concatenate untrusted values as raw HTML. The compiler-generated SSR component return value (`String`) is the trusted output boundary: it contains only markup the compiler emitted, with application values escaped through `escape_text`/`escape_attr`. `TrustedHtml` is the explicit boundary for reviewed renderers that emit markup directly; untrusted text must pass through `escape_text`/`escape_attr` before entering either boundary. `Children::from_trusted_html` and `into_html` finalize already-rendered compiler output; they do not escape arbitrary application strings.

Only explicitly registered serializable state is emitted. Registration has a stable key, serializable value, and root/component scope. No automatic serialization of all signals or props. Duplicate keys/unsupported values are errors. The emitted payload is a versioned JSON envelope with `version` and an object-valued `values` member; the client validates script type, JSON syntax, envelope shape, and protocol version before activating hydration.

The public registration API is `StateCollector::register<T: Serialize>(key,
value)`. Keys are unique within one root and values are emitted in sorted-key
order. `read_hydration_state` validates the script element and returns a
`HydrationState`; `HydrationState::get<T: DeserializeOwned>(key)` performs
typed lookup and returns an explicit missing/type error. `hydrate_existing`
and `hydrate_existing_with_template` both validate the state payload before
rendering or activating any effect or listener. `TrustedHtml` is an owned
boundary for compiler-generated or reviewed renderer output; untrusted text
must pass through `escape_text`/`escape_attr` first.

## 4. Marker protocol

Markers are deterministic, sequential, depth-first, and scoped to one hydration root. Marker IDs are sequential per `rsx!` invocation (component template), and client and SSR emit identical IDs for that template. Nested component templates have their own template ID spaces; hydration resolves each marker within the active component/range target and validates marker order/kind there, so duplicate marker strings in disjoint scopes are unambiguous and duplicates inside one template scope are errors. Markers distinguish at least dynamic text slots (`tN` followed by a dedicated text node and `teN`), dynamic child ranges, and component/root boundaries where needed. Client and SSR use the same slot traversal algorithm. Marker schema has a version.

## 5. Hydration algorithm

1. Read/validate state payload and protocol version.
2. Resolve expected root and slot manifest.
3. Traverse existing DOM once to locate markers and expected elements.
4. Validate node kind, tag/namespace, marker identity/order, and range boundaries.
5. Build stable handles to existing nodes.
6. Adopt existing dynamic-range content.
7. Attach effects/listeners only after structural validation succeeds.
8. Mark root hydrated.

Hydration MUST reuse the exact server nodes and MUST NOT clone a second tree. No listener is attached before validation completes.

## 6. Mismatch taxonomy

Missing/duplicate marker; unexpected marker kind; wrong tag/namespace; wrong node kind; reordered markers; missing static node; unexpected extra node in strict region; incompatible state version; unsupported/nondeterministic region.

Diagnostic includes root/component identity, slot ID, expected vs actual node/marker, and source span when available.

## 7. Recovery

Strict failure is default: leave root unhydrated and report structured diagnostics. Optional recovery is explicit root-level client remount: dispose partial hydration resources, replace only the failed root container contents, mount once, and report hydration abandonment. No silent subtree patching or partial success.

The client API exposes `read_hydration_state()` for explicit state consumption
and `HydrationState::get(key)` for registered values. `diagnose_hydration_template`
returns a structured `HydrationDiagnostic` without activating the root. During a
generated transaction, `handle_result` records the first recoverable failure;
listeners and effects are activated only when the complete render succeeds.

## 8. Tests

Marker parity; escaping; safe JSON; deterministic output; successful hydration preserves node object identity; missing/duplicate/reordered/wrong-kind/extra nodes; state version mismatch; no listeners on failed validation; explicit remount; no duplicate DOM.

## 9. v0.2.0 development reload

The development server may request a new SSR/client generation after a source
change. A successful generation MUST use one compiler version and one marker
protocol for both outputs. A failed generation MUST leave the last known-good
HTML/assets active and MUST report the structured diagnostic.

When a browser receives a replacement generation, it MUST dispose the current
root and then perform the normal mount or strict hydration transaction. It
MUST NOT attach listeners or effects from the new generation before structural
validation succeeds. Generation IDs prevent an older asynchronous build or
browser event from replacing a newer one.

Development reload and hot replacement do not change the hydration guarantee:
the browser still adopts existing server nodes, never clones a second tree,
and never silently repairs a mismatched subtree.

For the v0.2.0 workflow, the public development supervisor owns the public
HTTP port and may proxy to a health-checked native SSR child on an internal
loopback port. After a successful SSR build it switches to the new child before
stopping the old one. The browser receives a full reload when the SSR output or
document shell changes; client-only changes may use root-scoped HMR.
