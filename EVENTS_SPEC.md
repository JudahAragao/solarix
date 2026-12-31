# Events Specification

## 1. Model

Native element event attributes such as `onClick={...}` compile to direct DOM listeners. v0.1.0 does not use delegated events. Event-looking attributes on custom components are ordinary Rust props.

## 2. Listener descriptor

Internal descriptor contains event name, callback, capture, passive, once, prevent-default, stop-propagation, and owning scope. The public syntax may initially expose only `onEvent={closure}` with default options; unsupported modifiers must be rejected, not guessed.

## 3. Defaults

- `capture = false`
- `passive = false`
- `once = false`
- no implicit `prevent_default`
- no implicit `stop_propagation`

Solarix must not infer that submit/click should cancel browser defaults. Cancellation is explicit.

## 4. Propagation and cancellation

Preserve native DOM capture, target, and bubble semantics. `stopPropagation` stops further propagation; `stopImmediatePropagation` stops later listeners on the same target where supported. Passive listeners cannot prevent default; reject an incompatible passive + prevent-default configuration.

Handlers receive native `web_sys::Event` or a typed wrapper. Target casts remain explicit and fallible.

## 5. Listener ownership

`add_event_listener` returns an owning handle retaining the `Closure`, target, event name, and capture/options data. Disposal removes the exact listener and releases the closure. The owning component/range scope disposes it on unmount/replacement. Unconditional `Closure::forget()` is prohibited.

For `once`, update handle state after the browser removes the listener; later disposal remains idempotent and releases the closure.

## 6. Tests

Capture/bubble order; default prevention; passive constraints; stop propagation;
`stopImmediatePropagation` for later same-target listeners; once; unmount
cleanup; list replacement cleanup; closure release; signal updates inside
handlers.

The v0.1.0 public `.rsx` grammar exposes only `on` followed by a non-empty
ASCII event name, for example `onClick` and `onInput`. The runtime converts the
name to the browser event spelling using the documented lowercase mapping.
Capture/passive/once/prevent-default/stop-propagation options are runtime
descriptor fields, not implicit `.rsx` modifiers; unsupported modifier syntax
is rejected by the compiler. Handlers have type `FnMut(web_sys::Event) + 'static`.
