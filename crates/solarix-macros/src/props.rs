//! Prop spreading support for `rsx!`.
//!
//! `{...props}` on a native element lowers to `::solarix::spread_props`.
//! The trait lives in the `solarix` facade crate so both targets share it.
