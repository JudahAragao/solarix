//! Solarix meta-crate.
//!
//! Re-exports `solarix-reactivity`, `solarix-dom`, `solarix-ssr`, and the
//! `rsx!` procedural macro. Target-aware facade for Solarix applications.

extern crate self as solarix;

pub use solarix_dom as dom;
pub use solarix_macros::rsx;
pub use solarix_reactivity as reactivity;
pub use solarix_ssr as ssr;

pub mod props;
pub use props::{SpreadProps, spread_props};

pub use solarix_reactivity::{Context, createContext, createStore};

/// Reads the nearest provided value for `ctx`.
///
/// On the client the active owner scope chain is searched first, so context
/// values have the same lifetime as their provider scope. On the server, and
/// as a fallback when no owner scope is installed, the scoped provider stack
/// is used.
#[allow(non_snake_case)]
pub fn useContext<T: Clone + 'static>(ctx: &Context<T>) -> T {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(scope) = solarix_dom::OwnerScope::current()
            && let Some(value) = scope.context_value(ctx.id())
        {
            return value;
        }
    }
    solarix_reactivity::useContext(ctx)
}

/// Props for a context provider component.
pub struct ContextProviderProps<T> {
    pub value: T,
    #[cfg(target_arch = "wasm32")]
    pub children: solarix_dom::Children,
    #[cfg(not(target_arch = "wasm32"))]
    pub children: solarix_ssr::Children,
}

#[cfg(target_arch = "wasm32")]
pub mod router {
    pub use solarix_dom::router::*;
}

#[cfg(target_arch = "wasm32")]
pub use solarix_dom::{Children, DomNode, OwnerScope};

#[cfg(not(target_arch = "wasm32"))]
pub use solarix_ssr::{Children, StateCollector};

pub mod prelude {
    pub use crate::useContext;
    pub use solarix_macros::rsx;
    pub use solarix_reactivity::{Context, createContext};
    pub use solarix_reactivity::{
        EffectHandle, Memo, ReadSignal, WriteSignal, batch, create_effect, create_memo,
        create_signal, createStore, flush_pending, untracked,
    };

    #[cfg(target_arch = "wasm32")]
    pub use solarix_dom::router::{navigate, use_params, use_query};
    #[cfg(target_arch = "wasm32")]
    pub use solarix_dom::{Children, DomNode, OwnerScope};

    #[cfg(not(target_arch = "wasm32"))]
    pub use solarix_ssr::{Children, StateCollector};
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod context_provider_tests {
    use super::{Context, SpreadProps, createContext, rsx, useContext};

    thread_local! {
        static THEME: Context<&'static str> = createContext("dark");
    }

    fn read_theme() -> &'static str {
        THEME.with(useContext)
    }

    pub struct ChildProps {}

    #[allow(non_snake_case)]
    fn Child(_props: ChildProps) -> String {
        let theme = read_theme();
        rsx! { <span>{theme}</span> }
    }

    #[test]
    fn context_provider_component_scopes_value_and_restores_after_render() {
        let html: String = THEME.with(|theme| {
            rsx! {
                <div>
                    <theme.Provider value={"light"}>
                        <Child />
                    </theme.Provider>
                </div>
            }
        });
        assert!(html.contains("light"), "{html}");
        assert!(!html.contains("dark"), "{html}");
        assert_eq!(read_theme(), "dark");
    }

    struct BadProps;

    impl SpreadProps for BadProps {
        fn spread_into<F>(&self, mut f: F)
        where
            F: FnMut(&str, &dyn std::any::Any),
        {
            f("title", &7u64);
        }
    }

    #[test]
    #[should_panic(expected = "unsupported spread prop value type for `title`")]
    fn spread_unsupported_value_type_fails_explicitly() {
        let props = BadProps;
        let _html: String = rsx! { <div {...props}></div> };
    }
}
