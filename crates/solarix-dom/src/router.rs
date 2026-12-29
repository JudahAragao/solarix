//! Client-side router runtime for the WASM target.
//!
//! The router is a component runtime, not a tree reconciler: every route swap
//! renders the page function into the existing dynamic range, disposing the
//! previous page scope first. State is single-threaded (`thread_local!` plus
//! signals) and no `Send`/`Sync` guarantee is made.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use solarix_reactivity::{ReadSignal, WriteSignal, create_signal};
use solarix_ssr::router::{match_routes, parse_query, split_path_query};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Event, EventTarget, MouseEvent, Window};

use crate::{DomNode, OwnerScope};

fn router_error(message: impl AsRef<str>) -> JsValue {
    JsValue::from_str(&format!("solarix-router: {}", message.as_ref()))
}

/// A route declaration as consumed by the client router runtime.
#[derive(Clone, Copy)]
pub struct Route {
    pub path: &'static str,
    pub page: fn() -> DomNode,
    pub scroll: bool,
    pub guard: Option<fn() -> Option<&'static str>>,
}

#[derive(Clone, PartialEq, Eq)]
struct LocationSnapshot {
    path: String,
    search: String,
    params: BTreeMap<String, String>,
    route_index: Option<usize>,
}

struct RouterState {
    routes: Vec<Route>,
    location: ReadSignal<LocationSnapshot>,
    set_location: WriteSignal<LocationSnapshot>,
    saved_scroll: BTreeMap<String, f64>,
    current_path: String,
    current_scroll: bool,
    current_params: BTreeMap<String, String>,
    current_query: BTreeMap<String, String>,
    token: Option<Rc<()>>,
}

thread_local! {
    static ROUTER_STATE: RefCell<Option<RouterState>> = const { RefCell::new(None) };
}

fn window() -> Result<Window, JsValue> {
    web_sys::window().ok_or_else(|| router_error("window is unavailable"))
}

fn location_href(path: &str, search: &str) -> String {
    if search.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{search}")
    }
}

fn browser_location(window: &Window) -> Result<(String, String), JsValue> {
    let location = window.location();
    let pathname = location.pathname()?;
    let search = location.search()?;
    let search = search.strip_prefix('?').unwrap_or(&search).to_owned();
    Ok((pathname, search))
}

struct ResolvedDestination {
    snapshot: LocationSnapshot,
    redirected: bool,
}

fn resolve_destination(routes: &[Route], path: &str, search: &str) -> ResolvedDestination {
    let mut current_path = path.to_owned();
    let mut current_search = search.to_owned();
    let mut redirected = false;
    let patterns = routes
        .iter()
        .map(|route| route.path)
        .collect::<Vec<&'static str>>();
    for _ in 0..=solarix_ssr::router::ROUTER_REDIRECT_LIMIT {
        match match_routes(&current_path, &patterns) {
            Some((index, params)) => {
                let redirect = routes
                    .get(index)
                    .and_then(|route| route.guard)
                    .and_then(solarix_reactivity::untracked);
                if let Some(target) = redirect {
                    let (next_path, next_search) = split_path_query(target);
                    current_path = next_path.to_owned();
                    current_search = next_search.to_owned();
                    redirected = true;
                    continue;
                }
                return ResolvedDestination {
                    snapshot: LocationSnapshot {
                        path: current_path,
                        search: current_search,
                        params,
                        route_index: Some(index),
                    },
                    redirected,
                };
            }
            None => {
                return ResolvedDestination {
                    snapshot: LocationSnapshot {
                        path: current_path,
                        search: current_search,
                        params: BTreeMap::new(),
                        route_index: None,
                    },
                    redirected,
                };
            }
        }
    }
    ResolvedDestination {
        snapshot: LocationSnapshot {
            path: current_path,
            search: current_search,
            params: BTreeMap::new(),
            route_index: None,
        },
        redirected,
    }
}

fn save_current_scroll(window: &Window) {
    let path = ROUTER_STATE.with(|cell| {
        let borrow = cell.borrow();
        let state = borrow.as_ref()?;
        state.current_scroll.then(|| state.current_path.clone())
    });
    let Some(path) = path else {
        return;
    };
    let Ok(y) = window.scroll_y() else {
        return;
    };
    ROUTER_STATE.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            state.saved_scroll.insert(path, y);
        }
    });
}

fn update_current_route(state: &mut RouterState, snapshot: &LocationSnapshot) {
    state.current_path = snapshot.path.clone();
    state.current_scroll = snapshot
        .route_index
        .and_then(|index| state.routes.get(index))
        .is_some_and(|route| route.scroll);
    state.current_params = snapshot.params.clone();
    state.current_query = parse_query(&snapshot.search);
}

fn set_location_snapshot(
    window: &Window,
    routes: &[Route],
    snapshot: LocationSnapshot,
    history_action: Option<HistoryAction>,
) -> Result<(), JsValue> {
    match history_action {
        Some(HistoryAction::Push) => {
            let href = location_href(&snapshot.path, &snapshot.search);
            window
                .history()?
                .push_state_with_url(&JsValue::NULL, "", Some(&href))?;
        }
        None => {}
    }
    let set = ROUTER_STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(state) = borrow.as_mut() else {
            return Ok(None);
        };
        if !routes.is_empty() {
            state.routes = routes.to_vec();
        }
        update_current_route(state, &snapshot);
        Ok::<Option<WriteSignal<LocationSnapshot>>, JsValue>(Some(state.set_location.clone()))
    })?;
    if let Some(set) = set {
        set.set(snapshot);
    }
    Ok(())
}

enum HistoryAction {
    Push,
}

fn initialize_state(window: &Window, routes: Vec<Route>) -> Result<(), JsValue> {
    let (path, search) = browser_location(window)?;
    let resolved = resolve_destination(&routes, &path, &search);
    let href = location_href(&resolved.snapshot.path, &resolved.snapshot.search);
    window
        .history()?
        .replace_state_with_url(&JsValue::NULL, "", Some(&href))?;
    let (location, set_location) = create_signal(resolved.snapshot.clone());
    let mut state = RouterState {
        routes,
        location,
        set_location,
        saved_scroll: BTreeMap::new(),
        current_path: String::new(),
        current_scroll: false,
        current_params: BTreeMap::new(),
        current_query: BTreeMap::new(),
        token: None,
    };
    update_current_route(&mut state, &resolved.snapshot);
    ROUTER_STATE.with(|cell| *cell.borrow_mut() = Some(state));
    Ok(())
}

fn install_router_scope(window: &Window, owner: &OwnerScope, token: Rc<()>) -> Result<(), JsValue> {
    let target: EventTarget = window.clone().unchecked_into();
    crate::listen_on_target(target, "popstate", owner, move |_| {
        if let Err(error) = handle_popstate() {
            crate::throw(error);
        }
    })?;
    ROUTER_STATE.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            state.token = Some(Rc::clone(&token));
        }
    });
    owner
        .register_cleanup(move || {
            ROUTER_STATE.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let matches = borrow
                    .as_ref()
                    .and_then(|state| state.token.as_ref())
                    .is_some_and(|current| Rc::ptr_eq(current, &token));
                if matches {
                    *borrow = None;
                }
            });
        })
        .map_err(|_| router_error("router owner scope is disposed"))
}

fn schedule_scroll_restore(window: &Window, y: f64) {
    // Call once immediately so synchronous observers see the restored offset,
    // then again in a microtask after the range commit has inserted the new
    // page nodes into the document.
    window.scroll_to_with_x_and_y(0.0, y);
    let window_for_microtask = window.clone();
    let callback = Closure::once_into_js(move || {
        window_for_microtask.scroll_to_with_x_and_y(0.0, y);
    });
    let callback: js_sys::Function = callback.unchecked_into();
    window.queue_microtask(&callback);
}

fn empty_route_output() -> Result<DomNode, JsValue> {
    if crate::hydration_target_active() {
        crate::clone_template_for_hydration("")
    } else {
        crate::clone_template("")
    }
}

/// Renders the page for the current location into the router range.
///
/// The returned node is the matched page component's root. The surrounding
/// dynamic range owns page scope disposal and stable anchors; the router
/// never mutates the DOM itself.
pub fn render_router(routes: Vec<Route>) -> Result<DomNode, JsValue> {
    let window = window()?;
    if ROUTER_STATE.with(|cell| cell.borrow().is_none()) {
        initialize_state(&window, routes.clone())?;
    }
    let owner = OwnerScope::current()
        .ok_or_else(|| router_error("router rendered without an owner scope"))?;

    let snapshot = ROUTER_STATE.with(|cell| -> Result<LocationSnapshot, JsValue> {
        let mut borrow = cell.borrow_mut();
        let state = borrow
            .as_mut()
            .ok_or_else(|| router_error("router state is unavailable"))?;
        state.routes = routes.clone();
        let snapshot = state.location.get();
        update_current_route(state, &snapshot);
        Ok(snapshot)
    })?;

    let (route, saved_scroll) = ROUTER_STATE.with(|cell| {
        let borrow = cell.borrow();
        let Some(state) = borrow.as_ref() else {
            return (None, None);
        };
        let route = snapshot
            .route_index
            .and_then(|index| state.routes.get(index).copied());
        let saved_scroll = if route.is_some_and(|route| route.scroll) {
            state.saved_scroll.get(&snapshot.path).copied()
        } else {
            None
        };
        (route, saved_scroll)
    });

    let output = match route {
        Some(route) => (route.page)(),
        None => empty_route_output()?,
    };

    let token = Rc::new(());
    install_router_scope(&window, &owner, token)?;
    if let Some(y) = saved_scroll
        && !crate::hydration_in_progress()
    {
        schedule_scroll_restore(&window, y);
    }
    Ok(output)
}

/// Navigates to `path`, pushes a history entry and triggers a page swap.
///
/// Calling this during component construction is allowed; the swap is
/// scheduled by the reactive scheduler after the current mount completes.
pub fn navigate(path: impl AsRef<str>) {
    if let Err(error) = navigate_inner(path.as_ref()) {
        crate::throw(error);
    }
}

fn navigate_inner(href: &str) -> Result<(), JsValue> {
    let window = window()?;
    let (path, search) = split_path_query(href);
    let routes = ROUTER_STATE.with(|cell| cell.borrow().as_ref().map(|state| state.routes.clone()));
    let Some(routes) = routes else {
        window.history()?.push_state_with_url(
            &JsValue::NULL,
            "",
            Some(&location_href(path, search)),
        )?;
        return Ok(());
    };
    let resolved = resolve_destination(&routes, path, search);
    save_current_scroll(&window);
    set_location_snapshot(
        &window,
        &routes,
        resolved.snapshot,
        Some(HistoryAction::Push),
    )
}

/// Returns the captured path parameters for the active route.
pub fn use_params() -> BTreeMap<String, String> {
    ROUTER_STATE.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|state| state.current_params.clone())
            .unwrap_or_default()
    })
}

/// Returns the parsed query string for the active location.
pub fn use_query() -> BTreeMap<String, String> {
    ROUTER_STATE.with(|cell| {
        if let Some(state) = cell.borrow().as_ref() {
            return state.current_query.clone();
        }
        web_sys::window()
            .and_then(|window| window.location().search().ok())
            .map(|search| parse_query(&search))
            .unwrap_or_default()
    })
}

fn handle_popstate() -> Result<(), JsValue> {
    let window = window()?;
    let (path, search) = browser_location(&window)?;
    let saved_scroll_path = ROUTER_STATE.with(|cell| {
        let borrow = cell.borrow();
        let state = borrow.as_ref()?;
        state.current_scroll.then(|| state.current_path.clone())
    });
    if let Some(previous_path) = saved_scroll_path
        && let Ok(y) = window.scroll_y()
    {
        ROUTER_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.saved_scroll.insert(previous_path, y);
            }
        });
    }
    let routes = ROUTER_STATE.with(|cell| cell.borrow().as_ref().map(|state| state.routes.clone()));
    let Some(routes) = routes else {
        return Ok(());
    };
    let resolved = resolve_destination(&routes, &path, &search);
    let history_action = resolved.redirected.then_some(HistoryAction::Push);
    set_location_snapshot(&window, &routes, resolved.snapshot, history_action)
}

/// Intercepts a `<Link>` click: left-click without modifiers cancels the
/// browser navigation, pushes history and swaps the route.
pub fn handle_link_click(href: &str, event: &Event) {
    if let Some(mouse) = event.dyn_ref::<MouseEvent>()
        && (mouse.button() != 0
            || mouse.ctrl_key()
            || mouse.meta_key()
            || mouse.shift_key()
            || mouse.alt_key())
    {
        return;
    }
    if !href.starts_with('/') {
        return;
    }
    event.prevent_default();
    navigate(href);
}

/// Clears router state (used by tests and explicit runtime teardown).
pub fn reset_router_state() {
    ROUTER_STATE.with(|cell| *cell.borrow_mut() = None);
}
