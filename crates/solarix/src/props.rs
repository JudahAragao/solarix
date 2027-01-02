//! Optional prop spreading support for `rsx!`.
//!
//! `rsx!` cannot inspect the fields of an arbitrary Rust struct. When a native
//! element uses `{...props}`, the macro emits a call to [`spread_props`]. The
//! value type must implement [`SpreadProps`] and yield each attribute name and
//! value explicitly.

/// Yields attribute name/value pairs for `{...props}` spreading.
pub trait SpreadProps {
    fn spread_into<F>(&self, f: F)
    where
        F: FnMut(&str, &dyn std::any::Any);
}

impl SpreadProps for () {
    fn spread_into<F>(&self, _f: F)
    where
        F: FnMut(&str, &dyn std::any::Any),
    {
    }
}

/// Applies a [`SpreadProps`] value to a callback.
///
/// This is the helper called by generated `rsx!` code for `{...props}` on a
/// native element. A type that does not implement [`SpreadProps`] produces a
/// trait-bound error that names `SpreadProps`.
pub fn spread_props<P, F>(props: &P, f: F)
where
    P: SpreadProps + ?Sized,
    F: FnMut(&str, &dyn std::any::Any),
{
    props.spread_into(f);
}

/// `{...props}` without a [`SpreadProps`] implementation is a compile error.
///
/// ```compile_fail
/// use solarix::rsx;
/// struct Props {
///     class: String,
/// }
/// fn render() {
///     let props = Props { class: String::from("a") };
///     let _ = rsx! { <div {...props}></div> };
/// }
/// ```
pub fn spread_props_requires_trait_doc() {}
