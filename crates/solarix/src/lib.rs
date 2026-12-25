//! Solarix meta-crate.
//!
//! Re-exports `solarix-reactivity`, `solarix-dom` and `solarix-ssr`.
//! Target-aware facade for Solarix applications.

pub use solarix_dom as dom;
pub use solarix_reactivity as reactivity;
pub use solarix_ssr as ssr;

#[cfg(target_arch = "wasm32")]
pub use solarix_dom::{Children, DomNode, OwnerScope};

#[cfg(not(target_arch = "wasm32"))]
pub use solarix_ssr::{Children, StateCollector};

pub mod prelude {
    pub use solarix_reactivity::{
        EffectHandle, Memo, ReadSignal, WriteSignal, batch, create_effect, create_memo,
        create_signal, flush_pending, untracked,
    };

    #[cfg(target_arch = "wasm32")]
    pub use solarix_dom::{Children, DomNode, OwnerScope};

    #[cfg(not(target_arch = "wasm32"))]
    pub use solarix_ssr::{Children, StateCollector};
}
