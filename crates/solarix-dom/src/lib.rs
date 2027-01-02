//! Real DOM primitives for Solarix client components.
//!
//! This crate targets the browser (`wasm32-unknown-unknown`) only. On other
//! targets it compiles to an empty crate, so native SSR code never links or
//! depends on browser APIs.
//!
//! The runtime contract is documented in `DOM_RUNTIME_SPEC.md`,
//! `EVENTS_SPEC.md` and `MEMORY_LIFECYCLE_SPEC.md`. The key rules:
//!
//! * Static templates are cloned from a native `<template>` element, never
//!   parsed with `DOMParser`.
//! * Handles wrap exact `Node` identities. Dynamic text updates a dedicated
//!   `Text` node and never rediscovers its target by index.
//! * Fallible DOM operations return `Result<_, JsValue>`.
//! * Event listener handles own their `Closure` and never call `forget()`.
//! * Owner scopes dispose children, listeners, effects and cleanup callbacks
//!   deterministically.

#![cfg(target_arch = "wasm32")]
#![forbid(unsafe_code)]

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::{Rc, Weak};

use solarix_reactivity::EffectHandle;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    AddEventListenerOptions, Document, Element, Event,
    EventListenerOptions as WebEventListenerOptions, EventTarget, HtmlButtonElement,
    HtmlFieldSetElement, HtmlInputElement, HtmlOptionElement, HtmlSelectElement,
    HtmlTemplateElement, HtmlTextAreaElement, Node,
};

pub mod router;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

fn dom_error(message: impl AsRef<str>) -> JsValue {
    JsValue::from_str(&format!("solarix-dom: {}", message.as_ref()))
}

fn detached_error(context: &str) -> JsValue {
    dom_error(format!("detached handle while {context}"))
}

const STATE_SCRIPT_ID: &str = "__SOLARIX_STATE__";
const STATE_PROTOCOL_VERSION: &str = "solarix:v1";

fn document() -> Result<Document, JsValue> {
    let window = web_sys::window().ok_or_else(|| dom_error("window is unavailable"))?;
    window
        .document()
        .ok_or_else(|| dom_error("document is unavailable"))
}

// ---------------------------------------------------------------------------
// DomNode
// ---------------------------------------------------------------------------

/// A checked wrapper around a real `web_sys::Node`.
///
/// The inner node is private. Handles returned by template resolution keep a
/// stable identity; updates never look up a node again by position.
#[derive(Debug, Clone)]
pub struct DomNode {
    node: Node,
    // Shared by handles resolved from one template. Once a managed template
    // node has been mounted, removing or reparenting it must make every
    // derived handle stale, even if the node is moved into another fragment.
    mounted: Rc<Cell<bool>>,
    // Only root/component handles retain the owner strongly. Handles resolved
    // from a root deliberately do not retain it, avoiding an owner/effect/
    // callback cycle while keeping the returned component alive.
    owner: Option<OwnerScope>,
    // A detached template fragment whose actions are bound to an already
    // existing hydration range. The wrapper is never inserted into the DOM.
    adopted: bool,
}

impl PartialEq for DomNode {
    fn eq(&self, other: &Self) -> bool {
        self.node.is_same_node(Some(&other.node))
    }
}

impl Eq for DomNode {}

impl DomNode {
    /// Wraps an existing `web_sys::Node`.
    pub fn from_node(node: Node) -> Self {
        let mounted = node.is_connected();
        Self {
            node,
            mounted: Rc::new(Cell::new(mounted)),
            owner: None,
            adopted: false,
        }
    }

    fn from_node_with_mounted(node: Node, mounted: Rc<Cell<bool>>) -> Self {
        Self {
            node,
            mounted,
            owner: None,
            adopted: false,
        }
    }

    /// Borrows the wrapped node for DOM interop (for example, mounting into a
    /// container).
    pub fn as_node(&self) -> &Node {
        &self.node
    }

    /// Consumes the wrapper and returns the inner node.
    pub fn into_node(self) -> Node {
        self.node
    }

    /// Returns the DOM `nodeType` value.
    pub fn node_type(&self) -> u16 {
        self.node.node_type()
    }

    /// Returns `true` when this handle wraps a `Text` node.
    pub fn is_text(&self) -> bool {
        self.node.node_type() == Node::TEXT_NODE
    }

    /// Returns `true` when this handle wraps an `Element` node.
    pub fn is_element(&self) -> bool {
        self.node.node_type() == Node::ELEMENT_NODE
    }

    /// Returns `true` when this node is connected to a document.
    pub fn is_connected(&self) -> bool {
        self.node.is_connected()
    }

    /// Returns `true` when both handles point to the exact same DOM node.
    pub fn is_same_node(&self, other: &DomNode) -> bool {
        self.node.is_same_node(Some(&other.node))
    }

    /// Returns the parent node, if any.
    pub fn parent(&self) -> Option<DomNode> {
        self.node
            .parent_node()
            .map(|node| Self::from_node_with_mounted(node, Rc::clone(&self.mounted)))
    }

    /// Returns the first child node, if any.
    ///
    /// Positional navigation is only valid during one-time resolution of a
    /// static template. Effects must capture the resolved handles instead of
    /// calling this method during updates.
    pub fn first_child(&self) -> Option<DomNode> {
        self.node
            .first_child()
            .map(|node| Self::from_node_with_mounted(node, Rc::clone(&self.mounted)))
    }

    /// Returns the next sibling node, if any.
    ///
    /// See [`DomNode::first_child`] for the navigation contract.
    pub fn next_sibling(&self) -> Option<DomNode> {
        self.node
            .next_sibling()
            .map(|node| Self::from_node_with_mounted(node, Rc::clone(&self.mounted)))
    }

    pub fn last_child(&self) -> Option<DomNode> {
        self.node
            .last_child()
            .map(|node| Self::from_node_with_mounted(node, Rc::clone(&self.mounted)))
    }

    /// Returns the node's text content, if any.
    pub fn text_content(&self) -> Option<String> {
        self.node.text_content()
    }

    /// Rejects operations on handles that were removed from their tree.
    ///
    /// A node is mutable when it is connected to a document, or when its root
    /// is a `DocumentFragment` that has not been mounted yet (the output of
    /// [`clone_template`]). Anything else is a detached handle and produces an
    /// explicit error instead of retargeting another node.
    fn ensure_mutable(&self, context: &str) -> Result<(), JsValue> {
        if self.mounted.get() && !self.node.is_connected() {
            return Err(detached_error(context));
        }
        if self.node.is_connected() {
            return Ok(());
        }
        let mut root = self.node.clone();
        while let Some(parent) = root.parent_node() {
            root = parent;
        }
        if root.node_type() == Node::DOCUMENT_FRAGMENT_NODE {
            Ok(())
        } else {
            Err(detached_error(context))
        }
    }

    fn require_element(&self, context: &str) -> Result<Element, JsValue> {
        if self.node.node_type() != Node::ELEMENT_NODE {
            return Err(dom_error(format!(
                "expected an Element while {context}, found node type {}",
                self.node.node_type()
            )));
        }
        self.node
            .clone()
            .dyn_into::<Element>()
            .map_err(|_| dom_error(format!("failed to cast node to Element while {context}")))
    }

    /// Updates the data of a dedicated `Text` node.
    ///
    /// Only `Text` nodes are accepted. Replacing the text of an element (which
    /// would remove its child nodes) requires
    /// [`DomNode::set_element_text_content`]. A detached handle produces an
    /// error.
    pub fn set_text_content(&self, text: &str) -> Result<(), JsValue> {
        self.ensure_mutable("updating a text slot")?;
        if self.node.node_type() != Node::TEXT_NODE {
            return Err(dom_error(format!(
                "set_text_content requires a Text node, found node type {}; use \
                 set_element_text_content to replace element children",
                self.node.node_type()
            )));
        }
        self.node.set_text_content(Some(text));
        Ok(())
    }

    /// Replaces the child nodes of an element with a single text node.
    ///
    /// This is an explicit element-level replacement. Dynamic text slots must
    /// target a dedicated `Text` node and use [`DomNode::set_text_content`] so
    /// sibling elements stay intact.
    pub fn set_element_text_content(&self, text: &str) -> Result<(), JsValue> {
        let element = self.require_element("replacing element text content")?;
        self.ensure_mutable("replacing element text content")?;
        element.set_text_content(Some(text));
        Ok(())
    }

    /// Sets an attribute on the exact element wrapped by this handle.
    pub fn set_attribute(&self, name: &str, value: &str) -> Result<(), JsValue> {
        let element = self.require_element("setting an attribute")?;
        self.ensure_mutable("setting an attribute")?;
        element.set_attribute(name, value)
    }

    /// Removes an attribute from the exact element wrapped by this handle.
    ///
    /// Removing an attribute that is not present succeeds, as in the DOM.
    pub fn remove_attribute(&self, name: &str) -> Result<(), JsValue> {
        let element = self.require_element("removing an attribute")?;
        self.ensure_mutable("removing an attribute")?;
        element.remove_attribute(name)
    }

    /// Sets or removes an HTML boolean attribute by presence/absence.
    ///
    /// When `active` is `true` the attribute is present with an empty value;
    /// when `false` it is removed.
    pub fn set_boolean_attribute(&self, name: &str, active: bool) -> Result<(), JsValue> {
        if active {
            self.set_attribute(name, "")
        } else {
            self.remove_attribute(name)
        }
    }

    /// Sets a supported DOM string property on its typed HTML element.
    /// Properties are deliberately separate from attributes so browser
    /// controls receive their native value rather than a stringified
    /// attribute snapshot.
    pub fn set_property_string(&self, name: &str, value: &str) -> Result<(), JsValue> {
        self.ensure_mutable("setting a DOM property")?;
        let element = self.require_element("setting a DOM property")?;
        if name == "value" {
            if let Ok(input) = element.clone().dyn_into::<HtmlInputElement>() {
                input.set_value(value);
                return Ok(());
            }
            if let Ok(textarea) = element.clone().dyn_into::<HtmlTextAreaElement>() {
                textarea.set_value(value);
                return Ok(());
            }
            if let Ok(select) = element.clone().dyn_into::<HtmlSelectElement>() {
                select.set_value(value);
                return Ok(());
            }
            if let Ok(option) = element.clone().dyn_into::<HtmlOptionElement>() {
                option.set_value(value);
                return Ok(());
            }
        }
        Err(dom_error(format!(
            "unsupported typed string property `{name}` on {}",
            element.tag_name()
        )))
    }

    /// Sets a supported DOM boolean property on its typed HTML element.
    pub fn set_property_bool(&self, name: &str, value: bool) -> Result<(), JsValue> {
        self.ensure_mutable("setting a DOM boolean property")?;
        let element = self.require_element("setting a DOM boolean property")?;
        match name {
            "checked" => {
                if let Ok(input) = element.clone().dyn_into::<HtmlInputElement>() {
                    input.set_checked(value);
                    return Ok(());
                }
            }
            "selected" => {
                if let Ok(option) = element.clone().dyn_into::<HtmlOptionElement>() {
                    option.set_selected(value);
                    return Ok(());
                }
            }
            "disabled" => {
                if let Ok(input) = element.clone().dyn_into::<HtmlInputElement>() {
                    input.set_disabled(value);
                    return Ok(());
                }
                if let Ok(button) = element.clone().dyn_into::<HtmlButtonElement>() {
                    button.set_disabled(value);
                    return Ok(());
                }
                if let Ok(select) = element.clone().dyn_into::<HtmlSelectElement>() {
                    select.set_disabled(value);
                    return Ok(());
                }
                if let Ok(textarea) = element.clone().dyn_into::<HtmlTextAreaElement>() {
                    textarea.set_disabled(value);
                    return Ok(());
                }
                if let Ok(fieldset) = element.clone().dyn_into::<HtmlFieldSetElement>() {
                    fieldset.set_disabled(value);
                    return Ok(());
                }
            }
            "readOnly" => {
                if let Ok(input) = element.clone().dyn_into::<HtmlInputElement>() {
                    input.set_read_only(value);
                    return Ok(());
                }
                if let Ok(textarea) = element.clone().dyn_into::<HtmlTextAreaElement>() {
                    textarea.set_read_only(value);
                    return Ok(());
                }
            }
            "required" => {
                if let Ok(input) = element.clone().dyn_into::<HtmlInputElement>() {
                    input.set_required(value);
                    return Ok(());
                }
                if let Ok(select) = element.clone().dyn_into::<HtmlSelectElement>() {
                    select.set_required(value);
                    return Ok(());
                }
                if let Ok(textarea) = element.clone().dyn_into::<HtmlTextAreaElement>() {
                    textarea.set_required(value);
                    return Ok(());
                }
            }
            "multiple" => {
                if let Ok(select) = element.clone().dyn_into::<HtmlSelectElement>() {
                    select.set_multiple(value);
                    return Ok(());
                }
            }
            _ => {}
        }
        Err(dom_error(format!(
            "unsupported typed boolean property `{name}` on {}",
            element.tag_name()
        )))
    }

    /// Sets a supported integer DOM property using its native web-sys setter.
    pub fn set_property_i32(&self, name: &str, value: i32) -> Result<(), JsValue> {
        self.ensure_mutable("setting a DOM integer property")?;
        let element = self.require_element("setting a DOM integer property")?;
        match name {
            "tabIndex" => {
                let html = element
                    .dyn_into::<web_sys::HtmlElement>()
                    .map_err(|_| dom_error("tabIndex requires an HTMLElement"))?;
                html.set_tab_index(value);
                Ok(())
            }
            "maxLength" => {
                if let Ok(input) = element.clone().dyn_into::<HtmlInputElement>() {
                    input.set_max_length(value);
                    return Ok(());
                }
                if let Ok(textarea) = element.clone().dyn_into::<HtmlTextAreaElement>() {
                    textarea.set_max_length(value);
                    return Ok(());
                }
                Err(dom_error("maxLength requires an input or textarea"))
            }
            "minLength" => {
                if let Ok(input) = element.clone().dyn_into::<HtmlInputElement>() {
                    input.set_min_length(value);
                    return Ok(());
                }
                if let Ok(textarea) = element.clone().dyn_into::<HtmlTextAreaElement>() {
                    textarea.set_min_length(value);
                    return Ok(());
                }
                Err(dom_error("minLength requires an input or textarea"))
            }
            _ => Err(dom_error(format!(
                "unsupported typed integer property `{name}` on {}",
                element.tag_name()
            ))),
        }
    }

    /// Creates a dedicated text node, or adopts the matching existing text
    /// node during hydration.
    pub fn from_text(text: &str) -> Self {
        text_node_or_adopt(text).unwrap_or_else(|error| throw(error))
    }

    /// Appends `child` as the last child of this node.
    ///
    /// Used for mounting a cloned template fragment into a document container.
    pub fn append_child(&self, child: &DomNode) -> Result<(), JsValue> {
        self.node.append_child(&child.node).map(|_| {
            child.mounted.set(true);
        })
    }

    /// Removes `child` from this node's children.
    pub fn remove_child(&self, child: &DomNode) -> Result<(), JsValue> {
        self.node.remove_child(&child.node).map(|_| ())
    }

    /// Disposes the owner scope associated with this root.
    pub fn dispose(&self) -> Result<(), JsValue> {
        let Some(owner) = &self.owner else {
            return Err(dom_error("DOM root has no owner scope"));
        };
        owner
            .dispose()
            .map_err(|error| dom_error(format!("DOM root cleanup failed: {error}")))
    }

    /// Disposes this root's owner scope and removes the exact root node from
    /// its current parent. Cleanup is attempted before DOM removal.
    pub fn unmount(&self) -> Result<(), JsValue> {
        let cleanup = self.dispose();
        let removal = if let Some(parent) = self.node.parent_node() {
            parent
                .remove_child(&self.node)
                .map(|_| ())
                .map_err(|error| dom_error(format!("DOM root removal failed: {error:?}")))
        } else {
            Ok(())
        };
        cleanup.and(removal)
    }

    fn mark_mounted(&self) {
        self.mounted.set(true);
    }

    fn with_owner(mut self, owner: OwnerScope) -> Self {
        self.owner = Some(owner);
        self
    }

    fn adopted(mut self) -> Self {
        self.adopted = true;
        self
    }

    fn is_adopted(&self) -> bool {
        self.adopted
    }
}

/// Clones a static HTML template into a new `DocumentFragment` wrapper.
///
/// The function creates a native `<template>` element, assigns `html` to it,
/// and deep-clones `template.content()`. `DOMParser` is not used. Each call
/// returns fresh nodes; callers mount the fragment and resolve handles from it
/// once.
pub fn clone_template(html: &str) -> Result<DomNode, JsValue> {
    let document = document()?;
    let template = document.create_element("template")?;
    template.set_inner_html(html);
    let template = template
        .dyn_into::<HtmlTemplateElement>()
        .map_err(|_| dom_error("failed to create a <template> element"))?;
    let content = template.content();
    let clone = content
        .clone_node_with_deep(true)
        .map_err(|_| dom_error("failed to clone <template> content"))?;
    Ok(DomNode::from_node(clone))
}

/// Fallible-free adapter used by generated code. Failures are converted into
/// an explicit JavaScript exception at the generated boundary; ordinary
/// runtime APIs remain fallible.
pub fn clone_template_or_throw(html: &str) -> DomNode {
    if !HYDRATION_CONSUMED.with(Cell::get)
        && let Some(root) = HYDRATION_ROOT.with(|slot| slot.borrow().clone())
    {
        validate_template_against_root(html, &root).unwrap_or_else(|error| throw(error));
        HYDRATION_CONSUMED.with(|consumed| consumed.set(true));
        return root;
    }
    if hydration_target_active() {
        return clone_template_for_hydration(html).unwrap_or_else(|error| throw(error));
    }
    clone_template(html).unwrap_or_else(|error| throw(error))
}

/// Converts a DOM failure into an explicit JavaScript exception. Generated
/// code uses this only after preserving the original error value; browser
/// callers can observe the exception without Rust panic/unwind semantics.
pub fn throw(error: JsValue) -> ! {
    if HYDRATION_ROOT.with(|root| root.borrow().is_some()) {
        let message = error.as_string().unwrap_or_else(|| format!("{error:?}"));
        std::panic::panic_any(HydrationActivationFailure(message));
    }
    wasm_bindgen::throw_val(error)
}

/// Handles a fallible construction operation emitted by the compiler. During
/// hydration the error is staged for the root transaction; during ordinary
/// mounting it remains an immediate JavaScript exception.
pub fn handle_result(result: Result<(), JsValue>) {
    if let Err(error) = result {
        if HYDRATION_ROOT.with(|root| root.borrow().is_some()) {
            record_hydration_failure(error);
        } else {
            throw(error);
        }
    }
}

#[allow(dead_code)]
struct HydrationActivationFailure(String);

fn walk_nodes(root: &Node, visit: &mut impl FnMut(&Node) -> bool) -> bool {
    if visit(root) {
        return true;
    }
    let mut child = root.first_child();
    while let Some(node) = child {
        if walk_nodes(&node, visit) {
            return true;
        }
        child = node.next_sibling();
    }
    false
}

fn node_within_scope(candidate: &Node, scope: &[Node]) -> bool {
    if scope.is_empty() {
        return true;
    }
    let mut current = Some(candidate.clone());
    while let Some(node) = current {
        if scope.iter().any(|root| node.is_same_node(Some(root))) {
            return true;
        }
        current = node.parent_node();
    }
    false
}

/// Resolves a versioned hydration comment in one preorder walk.
pub fn find_marker(root: &DomNode, marker: &str) -> Result<DomNode, JsValue> {
    let mounted = Rc::clone(&root.mounted);
    // Index-first lookup: during hydration the preflight walk already
    // registered every marker, so this is O(1) and never traverses the tree.
    if let Some(found) = HYDRATION_MARKER_INDEX.with(|index| {
        index.borrow().as_ref().and_then(|index| {
            let candidates = index.get(marker)?;
            let scope = if hydration_target_active() {
                HYDRATION_TARGETS.with(|targets| {
                    targets
                        .borrow()
                        .last()
                        .map(|target| target.nodes.clone())
                        .unwrap_or_default()
                })
            } else {
                vec![root.node.clone()]
            };
            candidates
                .iter()
                .find(|candidate| node_within_scope(candidate, &scope))
                .cloned()
                .or_else(|| candidates.last().cloned())
        })
    }) {
        return Ok(DomNode::from_node_with_mounted(found, Rc::clone(&mounted)));
    }
    // Fallback: full-tree walk (only when no index is active, e.g. outside
    // hydration). Count it so tests can assert zero full walks during hydration.
    HYDRATION_FULL_WALKS.with(|c| *c.borrow_mut() += 1);
    let roots = if root.is_adopted() {
        hydration_current_nodes()
    } else {
        vec![root.node.clone()]
    };
    if marker.starts_with("solarix:v1:re") {
        if let Some(id) = marker.strip_prefix("solarix:v1:re") {
            let start_marker = format!("solarix:v1:rs{id}");
            for root in &roots {
                let mut start = None;
                walk_nodes(root, &mut |node| {
                    if node.node_type() == Node::COMMENT_NODE
                        && node.node_value().as_deref() == Some(start_marker.as_str())
                    {
                        start = Some(node.clone());
                        true
                    } else {
                        false
                    }
                });
                if let Some(start) = start
                    && let Some(end) = matching_range_end(&start)
                    && end.node_value().as_deref() == Some(marker)
                {
                    return Ok(DomNode::from_node_with_mounted(end, Rc::clone(&mounted)));
                }
            }
        }
    } else {
        for root in &roots {
            let mut found = None;
            walk_nodes(root, &mut |node| {
                if node.node_type() == Node::COMMENT_NODE
                    && node.node_value().as_deref() == Some(marker)
                {
                    found = Some(node.clone());
                    true
                } else {
                    false
                }
            });
            if let Some(found) = found {
                return Ok(DomNode::from_node_with_mounted(found, Rc::clone(&mounted)));
            }
        }
    }
    Err(dom_error(format!("missing hydration marker `{marker}`")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerKind {
    Text,
    RangeStart,
    RangeEnd,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HydrationExpectation {
    pub marker: String,
    pub kind: MarkerKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HydrationError {
    MissingMarker {
        index: usize,
        marker: String,
    },
    UnexpectedMarker {
        index: usize,
        marker: String,
    },
    ReorderedMarker {
        index: usize,
        expected: String,
        actual: String,
    },
    DuplicateMarker {
        marker: String,
    },
    WrongMarkerKind {
        index: usize,
        marker: String,
        expected: MarkerKind,
        actual: MarkerKind,
    },
    UnbalancedRange {
        marker: String,
    },
}

impl fmt::Display for HydrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingMarker { index, marker } => {
                write!(f, "missing hydration marker {marker:?} at slot {index}")
            }
            Self::UnexpectedMarker { index, marker } => {
                write!(f, "unexpected hydration marker {marker:?} at slot {index}")
            }
            Self::ReorderedMarker {
                index,
                expected,
                actual,
            } => write!(
                f,
                "reordered hydration marker at slot {index}: expected {expected:?}, found {actual:?}"
            ),
            Self::DuplicateMarker { marker } => write!(f, "duplicate hydration marker {marker:?}"),
            Self::WrongMarkerKind {
                index,
                marker,
                expected,
                actual,
            } => write!(
                f,
                "wrong hydration marker kind at slot {index} for {marker:?}: expected {expected:?}, found {actual:?}"
            ),
            Self::UnbalancedRange { marker } => {
                write!(f, "unbalanced hydration range marker {marker:?}")
            }
        }
    }
}

impl std::error::Error for HydrationError {}

/// Structured diagnostic produced by template/root hydration validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HydrationDiagnostic {
    pub code: &'static str,
    pub root_node_type: u16,
    pub message: String,
}

impl fmt::Display for HydrationDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for HydrationDiagnostic {}

pub struct HydrationHandle {
    root: DomNode,
    markers: Vec<DomNode>,
}

fn marker_kind(marker: &str) -> Option<MarkerKind> {
    if marker.starts_with("solarix:v1:te") {
        None
    } else if marker.starts_with("solarix:v1:t") {
        Some(MarkerKind::Text)
    } else if marker.starts_with("solarix:v1:rs") {
        Some(MarkerKind::RangeStart)
    } else if marker.starts_with("solarix:v1:re") {
        Some(MarkerKind::RangeEnd)
    } else {
        None
    }
}

fn validate_range_balance(markers: &[String]) -> Result<(), HydrationError> {
    let mut stack = Vec::<String>::new();
    for marker in markers {
        if let Some(id) = marker.strip_prefix("solarix:v1:rs") {
            stack.push(id.to_owned());
        } else if let Some(id) = marker.strip_prefix("solarix:v1:re")
            && stack.pop().as_deref() != Some(id)
        {
            return Err(HydrationError::UnbalancedRange {
                marker: marker.clone(),
            });
        }
    }
    if let Some(id) = stack.pop() {
        return Err(HydrationError::UnbalancedRange {
            marker: format!("solarix:v1:rs{id}"),
        });
    }
    Ok(())
}

impl HydrationHandle {
    pub fn root(&self) -> &DomNode {
        &self.root
    }

    pub fn marker(&self, index: usize) -> Option<&DomNode> {
        self.markers.get(index)
    }
}

/// Strictly validates the marker stream before callers attach any effects or
/// listeners. It never mutates or clones the existing DOM.
pub fn hydrate(
    root: &DomNode,
    expected: &[HydrationExpectation],
) -> Result<HydrationHandle, HydrationError> {
    let mut actual = Vec::<(String, DomNode)>::new();
    walk_nodes(&root.node, &mut |node| {
        if node.node_type() == Node::COMMENT_NODE
            && let Some(value) = node.node_value()
            && value.starts_with("solarix:v1:")
            && !value.starts_with("solarix:v1:te")
        {
            actual.push((value, DomNode::from_node(node.clone())));
        }
        false
    });
    let actual_markers = actual
        .iter()
        .map(|(marker, _)| marker.clone())
        .collect::<Vec<_>>();
    let mut actual_seen = std::collections::BTreeSet::new();
    for (index, marker) in actual_markers.iter().enumerate() {
        if !actual_seen.insert(marker.clone()) {
            return Err(HydrationError::DuplicateMarker {
                marker: marker.clone(),
            });
        }
        if marker_kind(marker).is_none() {
            return Err(HydrationError::UnexpectedMarker {
                index,
                marker: marker.clone(),
            });
        }
    }
    validate_range_balance(&actual_markers)?;

    let mut seen = std::collections::BTreeSet::new();
    for (index, expectation) in expected.iter().enumerate() {
        if !seen.insert(expectation.marker.clone()) {
            return Err(HydrationError::DuplicateMarker {
                marker: expectation.marker.clone(),
            });
        }
        let Some(expected_kind) = marker_kind(&expectation.marker) else {
            return Err(HydrationError::UnexpectedMarker {
                index,
                marker: expectation.marker.clone(),
            });
        };
        if expected_kind != expectation.kind {
            return Err(HydrationError::WrongMarkerKind {
                index,
                marker: expectation.marker.clone(),
                expected: expectation.kind,
                actual: expected_kind,
            });
        }
        let Some((actual_marker, _)) = actual.get(index) else {
            return Err(HydrationError::MissingMarker {
                index,
                marker: expectation.marker.clone(),
            });
        };
        if actual_marker != &expectation.marker {
            if actual
                .iter()
                .skip(index + 1)
                .any(|(marker, _)| marker == &expectation.marker)
            {
                return Err(HydrationError::ReorderedMarker {
                    index,
                    expected: expectation.marker.clone(),
                    actual: actual_marker.clone(),
                });
            }
            return Err(HydrationError::UnexpectedMarker {
                index,
                marker: actual_marker.clone(),
            });
        }
        let actual_kind = marker_kind(actual_marker).expect("validated actual marker kind");
        if actual_kind != expectation.kind {
            return Err(HydrationError::WrongMarkerKind {
                index,
                marker: actual_marker.clone(),
                expected: expectation.kind,
                actual: actual_kind,
            });
        }
    }
    if actual.len() > expected.len() {
        return Err(HydrationError::UnexpectedMarker {
            index: expected.len(),
            marker: actual[expected.len()].0.clone(),
        });
    }
    validate_range_balance(
        &expected
            .iter()
            .map(|expectation| expectation.marker.clone())
            .collect::<Vec<_>>(),
    )?;
    Ok(HydrationHandle {
        root: root.clone(),
        markers: actual.into_iter().map(|(_, node)| node).collect(),
    })
}

thread_local! {
    static HYDRATION_ROOT: RefCell<Option<DomNode>> = const { RefCell::new(None) };
    static HYDRATION_CONSUMED: Cell<bool> = const { Cell::new(false) };
    static HYDRATION_TARGETS: RefCell<Vec<HydrationTarget>> = const { RefCell::new(Vec::new()) };
    static HYDRATION_FAILURE: RefCell<Option<JsValue>> = const { RefCell::new(None) };
    static HYDRATION_MARKER_INDEX: RefCell<Option<std::collections::HashMap<String, Vec<Node>>>> =
        const { RefCell::new(None) };
    /// Number of full-tree marker walks performed. Incremented every time
    /// `find_marker` falls back to traversing the DOM tree instead of
    /// consulting the preflight-built index. Compiled unconditionally so
    /// integration tests can observe it without `#[cfg(test)]`.
    static HYDRATION_FULL_WALKS: RefCell<usize> = const { RefCell::new(0) };
}

fn record_hydration_failure(error: JsValue) {
    HYDRATION_FAILURE.with(|failure| {
        if failure.borrow().is_none() {
            *failure.borrow_mut() = Some(error);
        }
    });
}

fn take_hydration_failure() -> Option<JsValue> {
    HYDRATION_FAILURE.with(|failure| failure.borrow_mut().take())
}

/// Number of full-tree marker walks performed. Incremented every time
/// `find_marker` falls back to traversing the DOM tree instead of consulting
/// the preflight-built index. Compiled unconditionally so integration tests
/// can observe it without `#[cfg(test)]`.
pub fn hydration_full_walk_count() -> usize {
    HYDRATION_FULL_WALKS.with(|c| *c.borrow())
}

struct HydrationTarget {
    nodes: Vec<Node>,
    current: Vec<Node>,
    cursor: usize,
}

struct HydrationTargetGuard;

impl Drop for HydrationTargetGuard {
    fn drop(&mut self) {
        HYDRATION_TARGETS.with(|targets| {
            let _ = targets.borrow_mut().pop();
        });
    }
}

fn hydration_target_active() -> bool {
    HYDRATION_TARGETS.with(|targets| !targets.borrow().is_empty())
}

pub(crate) fn hydration_in_progress() -> bool {
    HYDRATION_ROOT.with(|root| root.borrow().is_some())
}

fn text_node_or_adopt(text: &str) -> Result<DomNode, JsValue> {
    let document = document()?;
    if hydration_target_active() {
        let actual = HYDRATION_TARGETS.with(|targets| -> Result<Node, JsValue> {
            let mut targets = targets.borrow_mut();
            let target = targets
                .last_mut()
                .ok_or_else(|| dom_error("missing hydration target"))?;
            let actual = target.nodes.get(target.cursor).cloned().ok_or_else(|| {
                dom_error("hydration output has fewer roots than the server range")
            })?;
            if actual.node_type() != Node::TEXT_NODE || actual.node_value().as_deref() != Some(text)
            {
                return Err(dom_error("hydration static text mismatch"));
            }
            target.cursor += 1;
            target.current = vec![actual.clone()];
            Ok(actual)
        })?;
        return Ok(DomNode::from_node(actual).adopted());
    }
    let node = document.create_text_node(text);
    Ok(DomNode::from_node(node.into()))
}

fn hydration_current_nodes() -> Vec<Node> {
    HYDRATION_TARGETS.with(|targets| {
        targets
            .borrow()
            .last()
            .map(|target| target.current.clone())
            .unwrap_or_default()
    })
}

fn with_hydration_target<F, R>(start: &DomNode, end: &DomNode, f: F) -> Result<R, JsValue>
where
    F: FnOnce() -> R,
{
    let parent = start
        .node
        .parent_node()
        .ok_or_else(|| detached_error("entering a hydration range"))?;
    if end.node.parent_node().as_ref() != Some(&parent) {
        return Err(dom_error("hydration range anchors do not share a parent"));
    }
    let mut nodes = Vec::new();
    let mut cursor = start.node.next_sibling();
    let mut found_end = false;
    while let Some(node) = cursor {
        if node.is_same_node(Some(&end.node)) {
            found_end = true;
            break;
        }
        cursor = node.next_sibling();
        nodes.push(node);
    }
    if !found_end {
        return Err(dom_error("hydration range end is not after its start"));
    }
    HYDRATION_TARGETS.with(|targets| {
        targets.borrow_mut().push(HydrationTarget {
            nodes,
            current: Vec::new(),
            cursor: 0,
        });
    });
    let guard = HydrationTargetGuard;
    let result = f();
    let consumed = HYDRATION_TARGETS.with(|targets| {
        targets
            .borrow()
            .last()
            .map(|target| target.cursor == target.nodes.len())
            .unwrap_or(false)
    });
    drop(guard);
    if !consumed {
        return Err(dom_error(
            "hydration range output did not adopt all existing nodes",
        ));
    }
    Ok(result)
}

pub(crate) fn clone_template_for_hydration(html: &str) -> Result<DomNode, JsValue> {
    let expected = clone_template(html)?;
    let expected_nodes = child_nodes(&expected.node);
    HYDRATION_TARGETS.with(|targets| {
        let mut targets = targets.borrow_mut();
        let target = targets
            .last_mut()
            .ok_or_else(|| dom_error("missing hydration target"))?;
        let actual = target.nodes[target.cursor..].to_vec();
        compare_hydration_children(&expected_nodes, &actual)?;
        target.cursor = target.nodes.len();
        target.current = actual;
        Ok(expected.adopted())
    })
}

/// Runs generated component construction against an already rendered root.
///
/// The generated template is adopted only after its static node structure and
/// marker stream have been validated. Effects and listeners are registered by
/// the generated code after that validation point. This API is intentionally a
/// root-level operation; generated component and range constructors adopt
/// their bounded existing content while this root hydration context is active.
pub fn hydrate_existing<F>(root: &DomNode, render: F) -> Result<DomNode, JsValue>
where
    F: FnOnce() -> DomNode,
{
    if root.node_type() == Node::DOCUMENT_FRAGMENT_NODE {
        return Err(dom_error(
            "hydration root must be an existing element or node",
        ));
    }
    // SSR_HYDRATION §5 step 1: validate the optional state payload and
    // protocol version before touching the root or activating any resource.
    validate_hydration_state()?;
    // Reset ALL stale hydration state so this call starts from a clean
    // slate, even if a previous hydration attempt left state behind (e.g.
    // due to a panic or early return). This prevents test-to-test
    // contamination.
    HYDRATION_ROOT.with(|slot| slot.borrow_mut().take());
    HYDRATION_CONSUMED.with(|consumed| consumed.set(false));
    HYDRATION_TARGETS.with(|targets| targets.borrow_mut().clear());
    HYDRATION_FAILURE.with(|failure| failure.borrow_mut().take());
    HYDRATION_MARKER_INDEX
        .with(|index| *index.borrow_mut() = Some(std::collections::HashMap::new()));
    // M1: a root that is already hydrated cannot be hydrated again — the mark
    // is set only after a fully successful activation and is never cleared.
    if root.is_element()
        && let Ok(el) = root.require_element("checking hydration mark")
        && el.get_attribute("data-solarix-hydrated").as_deref() == Some("solarix:v1")
    {
        return Err(dom_error("hydration root already hydrated"));
    }
    HYDRATION_ROOT.with(|slot| {
        if slot.borrow().is_some() {
            return Err(dom_error("nested root hydration is not supported"));
        }
        *slot.borrow_mut() = Some(root.clone());
        Ok(())
    })?;
    let owner = OwnerScope::new();
    let owner_guard = owner.install();
    let result = catch_unwind(AssertUnwindSafe(render));
    drop(owner_guard);
    let consumed = HYDRATION_CONSUMED.with(Cell::get);
    let hydration_failure = take_hydration_failure();
    let activation = if hydration_failure.is_none() && consumed && result.is_ok() {
        match catch_unwind(AssertUnwindSafe(|| owner.activate())) {
            Ok(result) => result,
            Err(payload) => {
                let _ = owner.dispose();
                #[cfg(target_arch = "wasm32")]
                resume_unwind(payload);
                #[cfg(not(target_arch = "wasm32"))]
                let message = payload
                    .downcast_ref::<HydrationActivationFailure>()
                    .map(|failure| failure.0.as_str())
                    .unwrap_or("hydration activation panicked");
                #[cfg(not(target_arch = "wasm32"))]
                Err(dom_error(message))
            }
        }
    } else {
        Ok(())
    };
    HYDRATION_ROOT.with(|slot| slot.borrow_mut().take());
    HYDRATION_CONSUMED.with(|flag| flag.set(false));
    HYDRATION_TARGETS.with(|targets| targets.borrow_mut().clear());
    HYDRATION_MARKER_INDEX.with(|index| *index.borrow_mut() = None);
    match result {
        Ok(_) if hydration_failure.is_some() => {
            let _ = owner.dispose();
            match hydration_failure {
                Some(error) => Err(error),
                None => Err(dom_error("hydration failure state was lost")),
            }
        }
        Ok(value) if consumed && value.node.is_same_node(Some(&root.node)) => match activation {
            Ok(()) => {
                // AGENTS §9.4 step 8: mark the root as hydrated only after
                // complete structural validation and activation.
                if root.is_element() {
                    let _ = root.set_attribute("data-solarix-hydrated", "solarix:v1");
                }
                Ok(value.with_owner(owner))
            }
            Err(error) => {
                let _ = owner.dispose();
                Err(error)
            }
        },
        Ok(_) if consumed => {
            let _ = owner.dispose();
            Err(dom_error(
                "generated render returned a different root during hydration",
            ))
        }
        Ok(_) => {
            let _ = owner.dispose();
            Err(dom_error(
                "generated render did not consume the hydration root",
            ))
        }
        Err(payload) => {
            #[cfg(target_arch = "wasm32")]
            {
                let _ = owner.dispose();
                resume_unwind(payload);
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let message = payload
                    .downcast_ref::<HydrationActivationFailure>()
                    .map(|failure| failure.0.as_str())
                    .unwrap_or("hydration activation panicked");
                let _ = owner.dispose();
                Err(dom_error(message))
            }
        }
    }
}

/// Returns `true` when the root has been marked as hydrated by a successful
/// `hydrate_existing` call. The mark is set only after complete structural
/// validation and activation, and is never cleared — a hydrated root cannot
/// be hydrated again (AGENTS §9.4 step 8).
pub fn is_hydrated(node: &Node) -> bool {
    node.dyn_ref::<web_sys::Element>()
        .and_then(|el| el.get_attribute("data-solarix-hydrated"))
        .as_deref()
        .is_some_and(|value| value == "solarix:v1")
}

/// Report of a root-level remount after hydration failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemountReport {
    /// Always `true` on success: hydration was abandoned and the root was
    /// client-mounted instead.
    pub hydration_abandoned: bool,
}

/// Explicit root-level remount recovery after a failed hydration (SSR_HYDRATION §7).
///
/// Verifies the container is not already hydrated (rejects if the mark is
/// present), clears ONLY the container's contents, runs `mount` exactly once,
/// and reports that hydration was abandoned. No silent patching of subtrees.
pub fn remount_after_hydration_failure(
    container: &web_sys::Element,
    mount: impl FnOnce(),
) -> Result<RemountReport, JsValue> {
    // Reject if the root is already hydrated — remount is only for failed
    // hydration, not for re-mounting a healthy hydrated root.
    if is_hydrated(&Node::from(container.clone())) {
        return Err(dom_error("cannot remount an already hydrated root"));
    }
    // Reset any stale hydration state left by a failed hydration attempt so
    // subsequent operations start from a clean slate.
    HYDRATION_ROOT.with(|slot| slot.borrow_mut().take());
    HYDRATION_CONSUMED.with(|flag| flag.set(false));
    HYDRATION_TARGETS.with(|targets| targets.borrow_mut().clear());
    HYDRATION_FAILURE.with(|failure| failure.borrow_mut().take());
    HYDRATION_MARKER_INDEX.with(|index| *index.borrow_mut() = None);
    // Dispose any partial hydration resources owned by this container's root.
    // (OwnerScope disposal is handled by the failed hydrate_existing path;
    // here we only clear the DOM and run the caller's mount.)
    while let Some(child) = container.first_child() {
        container
            .remove_child(&child)
            .map_err(|error| dom_error(format!("remount clear failed: {error:?}")))?;
    }
    mount();
    Ok(RemountReport {
        hydration_abandoned: true,
    })
}

/// Validates the generated static template against an existing SSR root
/// without activating any effects or listeners.
pub fn validate_hydration_template(root: &DomNode, template: &str) -> Result<(), JsValue> {
    validate_template_against_root(template, root)
}

/// Returns a structured diagnostic instead of a JavaScript exception when a
/// root template cannot be adopted.
pub fn diagnose_hydration_template(
    root: &DomNode,
    template: &str,
) -> Result<(), HydrationDiagnostic> {
    validate_hydration_template(root, template).map_err(|error| HydrationDiagnostic {
        code: "E-HYDRATION-STRUCTURE",
        root_node_type: root.node_type(),
        message: error.as_string().unwrap_or_else(|| format!("{error:?}")),
    })
}

/// Fallible root hydration entry point for callers that retain the generated
/// static template. Preflight validation happens before the generated render
/// can register resources, so a mismatch is returned as `Err` rather than
/// crossing the generated panic boundary.
pub fn hydrate_existing_with_template<F>(
    root: &DomNode,
    template: &str,
    render: F,
) -> Result<DomNode, JsValue>
where
    F: FnOnce() -> DomNode,
{
    validate_hydration_state()?;
    validate_hydration_template(root, template)?;
    hydrate_existing(root, render)
}

/// Validates the optional SSR state envelope before hydration starts.
///
/// The payload is intentionally optional: applications that register no state
/// do not need to emit a script tag. When present, it must be a JSON object
/// with the versioned Solarix envelope and an object-valued `values` member.
#[derive(Debug, Clone)]
pub struct HydrationState {
    values: JsValue,
}

impl HydrationState {
    /// Returns a registered value by its stable SSR key.
    pub fn get(&self, key: &str) -> Result<Option<JsValue>, JsValue> {
        let value = js_sys::Reflect::get(&self.values, &JsValue::from_str(key))?;
        if value.is_undefined() {
            Ok(None)
        } else {
            Ok(Some(value))
        }
    }
}

/// Reads and validates the optional SSR state envelope before hydration.
/// Registered values remain available to the application for explicit signal
/// initialization; Solarix never infers which signal or prop they belong to.
pub fn read_hydration_state() -> Result<Option<HydrationState>, JsValue> {
    let document = document()?;
    let Some(script) = document.get_element_by_id(STATE_SCRIPT_ID) else {
        return Ok(None);
    };
    if script.tag_name() != "SCRIPT"
        || script.get_attribute("type").as_deref() != Some("application/json")
    {
        return Err(dom_error(
            "Solarix hydration state script has an invalid type",
        ));
    }
    let payload = script.text_content().unwrap_or_default();
    let value = js_sys::JSON::parse(&payload)
        .map_err(|_| dom_error("Solarix hydration state is not valid JSON"))?;
    let version = js_sys::Reflect::get(&value, &JsValue::from_str("version"))
        .map_err(|_| dom_error("Solarix hydration state has no version"))?;
    if version.as_string().as_deref() != Some(STATE_PROTOCOL_VERSION) {
        return Err(dom_error(
            "Solarix hydration state protocol version mismatch",
        ));
    }
    let values = js_sys::Reflect::get(&value, &JsValue::from_str("values"))
        .map_err(|_| dom_error("Solarix hydration state has no values"))?;
    if !values.is_object() || values.is_null() {
        return Err(dom_error(
            "Solarix hydration state values must be an object",
        ));
    }
    Ok(Some(HydrationState { values }))
}

pub fn validate_hydration_state() -> Result<(), JsValue> {
    read_hydration_state().map(|_| ())
}

fn validate_template_against_root(html: &str, actual: &DomNode) -> Result<(), JsValue> {
    let expected = clone_template(html)?;
    compare_hydration_node(&expected.node, &actual.node)
}

fn compare_hydration_node(expected: &Node, actual: &Node) -> Result<(), JsValue> {
    if expected.node_type() == Node::DOCUMENT_FRAGMENT_NODE {
        let expected_children = child_nodes(expected);
        if expected_children.len() == 1 && actual.node_type() != Node::DOCUMENT_FRAGMENT_NODE {
            return compare_hydration_node(&expected_children[0], actual);
        }
        return compare_hydration_children(&expected_children, &child_nodes(actual));
    }
    if expected.node_type() != actual.node_type() {
        return Err(dom_error(format!(
            "hydration node type mismatch: expected {}, found {}",
            hydration_node_description(expected),
            hydration_node_description(actual)
        )));
    }
    if expected.node_type() == Node::COMMENT_NODE {
        let expected_value = expected.node_value();
        if expected_value != actual.node_value() {
            return Err(dom_error("hydration marker value mismatch"));
        }
        // Register the marker in the preflight index so subsequent
        // find_marker calls are O(1) instead of full-tree walks.
        if let Some(value) = expected_value {
            HYDRATION_MARKER_INDEX.with(|index| {
                if let Some(index) = index.borrow_mut().as_mut() {
                    index
                        .entry(value.to_owned())
                        .or_default()
                        .push(actual.clone());
                }
            });
        }
        return Ok(());
    }
    if expected.node_type() == Node::TEXT_NODE {
        if expected.node_value() != actual.node_value() {
            return Err(dom_error("hydration static text mismatch"));
        }
        return Ok(());
    }
    if expected.node_type() == Node::ELEMENT_NODE {
        let expected_element = expected
            .dyn_ref::<Element>()
            .ok_or_else(|| dom_error("expected hydration element cast failed"))?;
        let actual_element = actual
            .dyn_ref::<Element>()
            .ok_or_else(|| dom_error("actual hydration element cast failed"))?;
        if expected_element.tag_name() != actual_element.tag_name()
            || expected_element.namespace_uri() != actual_element.namespace_uri()
        {
            return Err(dom_error("hydration tag or namespace mismatch"));
        }
        let attributes = expected_element.attributes();
        let mut dynamic_attributes = std::collections::BTreeSet::new();
        for index in 0..attributes.length() {
            let Some(attribute) = attributes.item(index) else {
                continue;
            };
            if attribute.name().starts_with("data-solarix-attr-")
                && let Some(name) = attribute.value().strip_prefix("solarix:v1:attr:")
            {
                dynamic_attributes.insert(name.to_owned());
                continue;
            }
            if actual_element.get_attribute(&attribute.name()) != Some(attribute.value()) {
                return Err(dom_error(format!(
                    "hydration static attribute mismatch for `{}`",
                    attribute.name()
                )));
            }
        }
        let actual_attributes = actual_element.attributes();
        for index in 0..actual_attributes.length() {
            let Some(attribute) = actual_attributes.item(index) else {
                continue;
            };
            let name = attribute.name();
            let expected_static =
                expected_element.has_attribute(&name) && !name.starts_with("data-solarix-attr-");
            if !expected_static && !dynamic_attributes.contains(&name) {
                return Err(dom_error(format!(
                    "hydration has an unexpected attribute `{name}`"
                )));
            }
        }
        return compare_hydration_children(&child_nodes(expected), &child_nodes(actual));
    }
    Ok(())
}

fn hydration_node_description(node: &Node) -> String {
    match node.node_type() {
        Node::ELEMENT_NODE => node
            .dyn_ref::<Element>()
            .map(|element| format!("element <{}>", element.tag_name()))
            .unwrap_or_else(|| "element".to_owned()),
        Node::COMMENT_NODE => format!("comment {:?}", node.node_value()),
        Node::TEXT_NODE => format!("text {:?}", node.node_value()),
        other => format!("node type {other}"),
    }
}

fn child_nodes(node: &Node) -> Vec<Node> {
    let mut children = Vec::new();
    let mut child = node.first_child();
    while let Some(current) = child {
        children.push(current.clone());
        child = current.next_sibling();
    }
    children
}

fn compare_hydration_children(expected: &[Node], actual: &[Node]) -> Result<(), JsValue> {
    let mut expected_index = 0;
    let mut actual_index = 0;
    while expected_index < expected.len() {
        let expected_node = &expected[expected_index];
        let actual_node = actual
            .get(actual_index)
            .ok_or_else(|| dom_error("hydration is missing a static node"))?;
        if expected_node.node_type() == Node::COMMENT_NODE {
            if let Some(marker) = expected_node.node_value()
                && marker.starts_with("solarix:v1:t")
            {
                compare_hydration_node(expected_node, actual_node)?;
                expected_index += 1;
                actual_index += 1;
                let expected_text = expected
                    .get(expected_index)
                    .ok_or_else(|| dom_error("hydration text slot has no dedicated text node"))?;
                let actual_text = actual.get(actual_index).ok_or_else(|| {
                    dom_error("hydration text slot is missing its dedicated text node")
                })?;
                if expected_text.node_type() != Node::TEXT_NODE
                    || actual_text.node_type() != Node::TEXT_NODE
                {
                    return Err(dom_error(
                        "hydration text slot is missing its dedicated text node",
                    ));
                }
                expected_index += 1;
                actual_index += 1;
                let expected_end = expected
                    .get(expected_index)
                    .ok_or_else(|| dom_error("hydration text slot has no end marker"))?;
                let actual_end = actual
                    .get(actual_index)
                    .ok_or_else(|| dom_error("hydration text slot is missing its end marker"))?;
                if expected_end.node_type() != Node::COMMENT_NODE
                    || !expected_end
                        .node_value()
                        .is_some_and(|value| value == marker.replace(":t", ":te"))
                {
                    return Err(dom_error("hydration text slot has an invalid end marker"));
                }
                compare_hydration_node(expected_end, actual_end)?;
                expected_index += 1;
                actual_index += 1;
                continue;
            }
            if let Some(marker) = expected_node.node_value()
                && marker.starts_with("solarix:v1:rs")
            {
                compare_hydration_node(expected_node, actual_node)?;
                expected_index += 1;
                actual_index += 1;
                let end_expected_index = expected[expected_index..]
                    .iter()
                    .position(|node| {
                        node.node_type() == Node::COMMENT_NODE
                            && node
                                .node_value()
                                .is_some_and(|value| value.starts_with("solarix:v1:re"))
                    })
                    .map(|offset| expected_index + offset)
                    .ok_or_else(|| dom_error("hydration range has no end marker"))?;
                let end_marker = &expected[end_expected_index];
                let actual_end_index = actual[actual_index..]
                    .iter()
                    .position(|node| {
                        let marker = end_marker.node_value();
                        node.node_type() == Node::COMMENT_NODE && node.node_value() == marker
                    })
                    .map(|offset| actual_index + offset)
                    .ok_or_else(|| dom_error("hydration range has no end marker"))?;
                compare_hydration_node(
                    end_marker,
                    actual
                        .get(actual_end_index)
                        .ok_or_else(|| dom_error("hydration range has no end marker"))?,
                )?;
                expected_index = end_expected_index + 1;
                actual_index = actual_end_index + 1;
                continue;
            }
        }
        compare_hydration_node(expected_node, actual_node)?;
        expected_index += 1;
        actual_index += 1;
    }
    if actual_index != actual.len() {
        return Err(dom_error("hydration has extra static nodes"));
    }
    Ok(())
}

/// Resolves a child-index path during the initial static binding pass.
pub fn resolve_path(root: &DomNode, path: &[usize]) -> Result<DomNode, JsValue> {
    let hydrating = HYDRATION_ROOT.with(|slot| slot.borrow().is_some());
    if root.is_adopted() {
        let nodes = hydration_current_nodes();
        let Some(first) = path.first() else {
            return Err(dom_error("empty static path during hydration"));
        };
        let mut current = nodes
            .get(*first)
            .cloned()
            .ok_or_else(|| dom_error(format!("missing hydrated node at static path {path:?}")))?;
        for index in path.iter().skip(1) {
            current = hydration_child_at(&current, *index).ok_or_else(|| {
                dom_error(format!("missing hydrated node at static path {path:?}"))
            })?;
        }
        let node = DomNode::from_node_with_mounted(current, Rc::clone(&root.mounted));
        if hydrating {
            return Ok(node.adopted());
        }
        return Ok(node);
    }
    let mut current = root.node.clone();
    let path = if hydrating && root.node_type() != Node::DOCUMENT_FRAGMENT_NODE {
        path.get(1..).unwrap_or_default()
    } else {
        path
    };
    for index in path {
        current = if hydrating {
            hydration_child_at(&current, *index)
        } else {
            let mut child = current.first_child();
            for _ in 0..*index {
                child = child.and_then(|node| node.next_sibling());
            }
            child
        }
        .ok_or_else(|| dom_error(format!("missing node at static path {path:?}")))?;
    }
    let node = DomNode::from_node_with_mounted(current, Rc::clone(&root.mounted));
    if hydrating {
        return Ok(node.adopted());
    }
    Ok(node)
}

fn hydration_child_at(parent: &Node, target: usize) -> Option<Node> {
    let mut logical_index = 0;
    let mut child = parent.first_child();
    while let Some(node) = child {
        if node.node_type() == Node::COMMENT_NODE
            && let Some(marker) = node.node_value()
        {
            if marker.starts_with("solarix:v1:rs") {
                if logical_index == target {
                    return Some(node);
                }
                logical_index += 1;
                let end = matching_range_end(&node)?;
                if logical_index == target {
                    return Some(end.clone());
                }
                logical_index += 1;
                child = end.next_sibling();
                continue;
            }
            if marker.starts_with("solarix:v1:t") {
                // Text slots occupy three physical nodes in both the static
                // template and the server output: <!--tN-->, the dedicated
                // text node, <!--teN-->. Count every node; never skip.
                if logical_index == target {
                    return Some(node);
                }
                logical_index += 1;
                child = node.next_sibling();
                continue;
            }
        }
        if logical_index == target {
            return Some(node);
        }
        logical_index += 1;
        child = node.next_sibling();
    }
    None
}

fn matching_range_end(start: &Node) -> Option<Node> {
    let mut depth = 0usize;
    let mut cursor = start.next_sibling();
    while let Some(node) = cursor {
        if node.node_type() == Node::COMMENT_NODE
            && let Some(marker) = node.node_value()
        {
            if marker.starts_with("solarix:v1:rs") {
                depth += 1;
            } else if marker.starts_with("solarix:v1:re") {
                if depth == 0 {
                    return Some(node);
                }
                depth -= 1;
            }
        }
        cursor = node.next_sibling();
    }
    None
}

/// Creates the dedicated text node immediately after a marker comment.
pub fn create_text_after(marker: &DomNode) -> Result<DomNode, JsValue> {
    if marker.node.node_type() != Node::COMMENT_NODE {
        return Err(dom_error("text slot marker is not a comment node"));
    }
    let parent = marker
        .node
        .parent_node()
        .ok_or_else(|| detached_error("creating a text slot"))?;
    let expected_end = marker
        .node
        .node_value()
        .and_then(|value| value.strip_prefix("solarix:v1:t").map(str::to_owned))
        .map(|id| format!("solarix:v1:te{id}"));
    if let Some(existing) = marker.node.next_sibling()
        && existing.node_type() == Node::TEXT_NODE
        && expected_end.as_deref().is_some_and(|end| {
            existing.next_sibling().is_some_and(|node| {
                node.node_type() == Node::COMMENT_NODE && node.node_value().as_deref() == Some(end)
            })
        })
    {
        return Ok(DomNode::from_node_with_mounted(
            existing,
            Rc::clone(&marker.mounted),
        ));
    }
    if HYDRATION_ROOT.with(|slot| slot.borrow().is_some()) {
        return Err(dom_error(
            "hydration text slot is missing its dedicated text node",
        ));
    }
    let text = document()?.create_text_node("");
    let reference = marker.node.next_sibling();
    parent.insert_before(&text, reference.as_ref())?;
    Ok(DomNode::from_node_with_mounted(
        text.into(),
        Rc::clone(&marker.mounted),
    ))
}

/// A one-shot, target-aware child payload. It intentionally does not
/// implement `Clone`.
pub struct Children {
    payload: Option<ChildrenPayload>,
}

enum ChildrenPayload {
    Fragment(DomNode),
    Deferred(Box<dyn FnOnce() -> DomNode>),
}

impl Children {
    pub fn from_fragment(fragment: DomNode) -> Self {
        Self {
            payload: Some(ChildrenPayload::Fragment(fragment)),
        }
    }

    /// Creates a one-shot child payload whose fragment is built only when the
    /// receiving component consumes it. This preserves ownership while
    /// allowing hydration to bind the child template to its existing range.
    pub fn deferred<F>(render: F) -> Self
    where
        F: FnOnce() -> DomNode + 'static,
    {
        Self {
            payload: Some(ChildrenPayload::Deferred(Box::new(render))),
        }
    }

    /// Consumes the one-shot child payload and returns the rendered fragment.
    pub fn into_fragment(self) -> DomNode {
        self.take_fragment()
    }

    fn take_fragment(mut self) -> DomNode {
        match self
            .payload
            .take()
            .unwrap_or_else(|| panic!("Solarix Children was consumed more than once"))
        {
            ChildrenPayload::Fragment(fragment) => fragment,
            ChildrenPayload::Deferred(render) => render(),
        }
    }
}

/// Installs a new owner if no component owner is active, or returns the
/// current owner for nested component construction.
pub fn ensure_owner_scope() -> OwnerScope {
    OwnerScope::current().unwrap_or_default()
}

/// Retains the owner on the returned root handle. Child handles intentionally
/// remain unowned weak views of the same DOM tree.
pub fn attach_owner(root: DomNode, owner: OwnerScope) -> DomNode {
    if root.node.node_type() == Node::DOCUMENT_FRAGMENT_NODE
        && let Some(child) = root.node.first_child()
        && child.next_sibling().is_none()
    {
        let _ = root.node.remove_child(&child);
        let mut root_node = DomNode::from_node_with_mounted(child, Rc::clone(&root.mounted));
        root_node.adopted = root.adopted;
        return root_node.with_owner(owner);
    }
    root.with_owner(owner)
}

/// Creates and registers a child component scope under the current owner.
pub fn child_scope() -> Result<OwnerScope, JsValue> {
    match OwnerScope::current() {
        Some(owner) => owner
            .child()
            .map_err(|_| dom_error("cannot create a child scope after disposal")),
        None => Ok(OwnerScope::new()),
    }
}

/// Creates an effect and transfers its handle to the current owner scope.
pub fn effect<F>(callback: F) -> Result<(), JsValue>
where
    F: FnMut() + 'static,
{
    let Some(owner) = OwnerScope::current() else {
        return Err(dom_error("effect created without an owner scope"));
    };
    let handle = if HYDRATION_ROOT.with(|root| root.borrow().is_some()) {
        solarix_reactivity::create_effect_deferred(callback)
    } else {
        solarix_reactivity::create_effect(callback)
    };
    owner
        .register_effect(handle)
        .map_err(|_| dom_error("effect owner scope is disposed"))
}

/// Adds a listener and transfers its owning handle to the current scope.
pub fn listen<F>(element: &DomNode, event: &str, handler: F) -> Result<(), JsValue>
where
    F: FnMut(Event) + 'static,
{
    let Some(owner) = OwnerScope::current() else {
        return Err(dom_error("listener created without an owner scope"));
    };
    if HYDRATION_ROOT.with(|root| root.borrow().is_some()) {
        event_target(element)?;
        let element = element.clone();
        let event = event.to_owned();
        owner
            .register_deferred_listener(move |owner| {
                let listener = add_event_listener(&element, &event, handler)?;
                owner
                    .register_listener(listener)
                    .map_err(|_| dom_error("listener owner scope is disposed"))
            })
            .map_err(|_| dom_error("listener owner scope is disposed"))?;
        return Ok(());
    }
    let listener = add_event_listener(element, event, handler)?;
    owner
        .register_listener(listener)
        .map_err(|_| dom_error("listener owner scope is disposed"))
}

/// Inserts a component's root fragment immediately before the end anchor.
pub fn insert_component_nodes(
    start: &DomNode,
    end: &DomNode,
    component: &DomNode,
) -> Result<(), JsValue> {
    component.mark_mounted();
    insert_node_before_end(start, end, &component.node)
}

/// Mounts a component into a bounded range, or adopts its existing SSR roots
/// during hydration. The component itself is still constructed exactly once;
/// only its DOM template binding changes between mount and hydration.
pub fn component_range<F>(start: &DomNode, end: &DomNode, render: F) -> Result<(), JsValue>
where
    F: FnOnce() -> DomNode,
{
    let hydrating = HYDRATION_ROOT.with(|root| root.borrow().is_some());
    let owner = OwnerScope::current();
    let child_count = owner.as_ref().map(OwnerScope::child_count);
    let component = match catch_unwind(AssertUnwindSafe(|| {
        if hydrating {
            match with_hydration_target(start, end, render) {
                Ok(component) => Ok(component),
                Err(error) => {
                    record_hydration_failure(error.clone());
                    Err(error)
                }
            }
        } else {
            Ok(render())
        }
    })) {
        Ok(Ok(component)) => component,
        Ok(Err(error)) => return Err(error),
        Err(payload) => {
            if let (Some(owner), Some(child_count)) = (owner, child_count) {
                owner.dispose_children_from(child_count);
            }
            resume_unwind(payload);
        }
    };
    if hydrating {
        if !component.is_adopted() {
            let _ = component.dispose();
            return Err(dom_error("component hydration produced a fresh root"));
        }
        Ok(())
    } else {
        match insert_component_nodes(start, end, &component) {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = component.dispose();
                Err(error)
            }
        }
    }
}

/// Inserts one-shot children immediately before the end anchor.
pub fn insert_children(start: &DomNode, end: &DomNode, children: Children) -> Result<(), JsValue> {
    let hydrating = HYDRATION_ROOT.with(|root| root.borrow().is_some());
    let fragment = if hydrating {
        with_hydration_target(start, end, || children.take_fragment())?
    } else {
        children.take_fragment()
    };
    if fragment.is_adopted() {
        Ok(())
    } else {
        fragment.mark_mounted();
        insert_node_before_end(start, end, &fragment.node)
    }
}

fn insert_node_before_end(start: &DomNode, end: &DomNode, node: &Node) -> Result<(), JsValue> {
    let parent = start
        .node
        .parent_node()
        .ok_or_else(|| detached_error("inserting dynamic output"))?;
    if end.node.parent_node().as_ref() != Some(&parent) {
        return Err(dom_error("range anchors do not share a parent"));
    }
    parent.insert_before(node, Some(&end.node))?;
    Ok(())
}

fn restore_detached_nodes(parent: &Node, nodes: &[Node], end: &Node) {
    for node in nodes {
        if node.parent_node().is_none() {
            let _ = parent.insert_before(node, Some(end));
        }
    }
}

/// Commits a prepared range output with rollback on a DOM insertion/removal
/// failure. The old nodes are restored when the commit cannot complete, while
/// the caller remains responsible for disposing the pending owner scope.
pub fn commit_range_nodes(
    parent: &Node,
    end: &Node,
    old_nodes: &[Node],
    pending_nodes: Vec<DomNode>,
) -> Result<(), JsValue> {
    let mut removed = Vec::new();
    for node in old_nodes {
        if let Err(error) = parent.remove_child(node) {
            restore_detached_nodes(parent, &removed, end);
            return Err(dom_error(format!(
                "dynamic range removal failed: {error:?}"
            )));
        }
        removed.push(node.clone());
    }

    let mut inserted = Vec::new();
    for node in pending_nodes {
        node.mark_mounted();
        if let Err(error) = parent.insert_before(&node.node, Some(end)) {
            for inserted_node in &inserted {
                let _ = parent.remove_child(inserted_node);
            }
            restore_detached_nodes(parent, old_nodes, end);
            return Err(dom_error(format!(
                "dynamic range insertion failed: {error:?}"
            )));
        }
        inserted.push(node.node.clone());
    }
    Ok(())
}

pub trait IntoDynamicNodes {
    fn into_dynamic_nodes(self) -> Vec<DomNode>;
}

impl IntoDynamicNodes for DomNode {
    fn into_dynamic_nodes(self) -> Vec<DomNode> {
        vec![self]
    }
}

impl IntoDynamicNodes for Vec<DomNode> {
    fn into_dynamic_nodes(self) -> Vec<DomNode> {
        self
    }
}

impl IntoDynamicNodes for std::vec::IntoIter<DomNode> {
    fn into_dynamic_nodes(self) -> Vec<DomNode> {
        self.collect()
    }
}

impl<I, F> IntoDynamicNodes for std::iter::Map<I, F>
where
    I: Iterator,
    F: FnMut(I::Item) -> DomNode,
{
    fn into_dynamic_nodes(self) -> Vec<DomNode> {
        self.collect()
    }
}

/// Builds dynamic range output in a child scope without committing it.
///
/// This fallible preparation primitive is useful when an application needs to
/// validate or assemble output before a range transaction. If rendering fails,
/// every resource registered during construction is disposed and the existing
/// range remains untouched. Successful callers own the returned scope until
/// they commit or dispose the prepared nodes.
pub fn prepare_range_output<F, O>(
    start: &DomNode,
    end: &DomNode,
    render: F,
) -> Result<(OwnerScope, Vec<DomNode>), JsValue>
where
    F: FnOnce() -> Result<O, JsValue>,
    O: IntoDynamicNodes,
{
    let parent = start
        .node
        .parent_node()
        .ok_or_else(|| detached_error("preparing dynamic range output"))?;
    if end.node.parent_node().as_ref() != Some(&parent) {
        return Err(dom_error("range anchors do not share a parent"));
    }
    let owner = OwnerScope::current()
        .ok_or_else(|| dom_error("dynamic range prepared without an owner scope"))?;
    let pending_scope = owner
        .child()
        .map_err(|_| dom_error("dynamic range owner scope is disposed"))?;
    let guard = pending_scope.install();
    let result = catch_unwind(AssertUnwindSafe(|| {
        render().map(IntoDynamicNodes::into_dynamic_nodes)
    }));
    drop(guard);
    match result {
        Ok(Ok(nodes)) => Ok((pending_scope, nodes)),
        Ok(Err(error)) => {
            let _ = pending_scope.dispose();
            Err(error)
        }
        Err(payload) => {
            let _ = pending_scope.dispose();
            resume_unwind(payload);
        }
    }
}

struct RangeState {
    parent: Node,
    start: Node,
    end: Node,
    owner: Weak<RefCell<ScopeInner>>,
    // The parent owner retains the mounted child scope. The range callback
    // keeps only a weak view so owner -> effect -> callback -> range cannot
    // become a strong cycle.
    mounted_scope: Option<Weak<RefCell<ScopeInner>>>,
    hydrated: bool,
}

/// Installs a non-keyed, whole-range effect. Preparation happens in a fresh
/// child scope; the old content is removed only after anchor validation.
pub fn range_effect<F, O>(start: &DomNode, end: &DomNode, mut render: F) -> Result<(), JsValue>
where
    F: FnMut() -> O + 'static,
    O: IntoDynamicNodes + 'static,
{
    let parent = start
        .node
        .parent_node()
        .ok_or_else(|| detached_error("creating a dynamic range"))?;
    if end.node.parent_node().as_ref() != Some(&parent) {
        return Err(dom_error("range anchors do not share a parent"));
    }
    let owner = OwnerScope::current()
        .ok_or_else(|| dom_error("dynamic range created without an owner scope"))?;
    let state = Rc::new(RefCell::new(RangeState {
        parent,
        start: start.node.clone(),
        end: end.node.clone(),
        owner: Rc::downgrade(&owner.0),
        mounted_scope: None,
        hydrated: false,
    }));
    let state_for_effect = Rc::clone(&state);
    let hydrating = HYDRATION_ROOT.with(|root| root.borrow().is_some());
    let callback = move || {
        let hydrate_initial = HYDRATION_ROOT.with(|root| root.borrow().is_some())
            && !state_for_effect.borrow().hydrated;
        if hydrate_initial {
            state_for_effect.borrow_mut().hydrated = true;
        }
        let Some(owner) = state_for_effect.borrow().owner.upgrade().map(OwnerScope) else {
            return;
        };
        let pending_scope = match owner.child() {
            Ok(scope) => scope,
            Err(_) => return,
        };
        let guard = pending_scope.install();
        let mut render_output = || render().into_dynamic_nodes();
        let pending_nodes = match catch_unwind(AssertUnwindSafe(|| {
            if hydrate_initial {
                let range = state_for_effect.borrow();
                match with_hydration_target(
                    &DomNode::from_node(range.start.clone()),
                    &DomNode::from_node(range.end.clone()),
                    render_output,
                ) {
                    Ok(nodes) => nodes,
                    Err(error) => {
                        record_hydration_failure(error);
                        Vec::new()
                    }
                }
            } else {
                render_output()
            }
        })) {
            Ok(nodes) => nodes,
            Err(payload) => {
                drop(guard);
                let _ = pending_scope.dispose();
                resume_unwind(payload);
            }
        };
        drop(guard);

        let mut range = state_for_effect.borrow_mut();
        let Some(parent) = range.start.parent_node() else {
            let _ = pending_scope.dispose();
            return;
        };
        if !parent.is_same_node(Some(&range.parent))
            || range.end.parent_node().as_ref() != Some(&parent)
        {
            let _ = pending_scope.dispose();
            return;
        }
        let mut cursor = range.start.next_sibling();
        let mut between = Vec::new();
        let mut found_end = false;
        while let Some(node) = cursor {
            if node.is_same_node(Some(&range.end)) {
                found_end = true;
                break;
            }
            cursor = node.next_sibling();
            between.push(node);
        }
        if !found_end {
            let _ = pending_scope.dispose();
            return;
        }

        if hydrate_initial {
            if pending_nodes.iter().any(|node| !node.is_adopted()) {
                let _ = pending_scope.dispose();
                return;
            }
            range.mounted_scope = Some(Rc::downgrade(&pending_scope.0));
            return;
        }

        if let Some(old_scope) = range
            .mounted_scope
            .take()
            .and_then(|scope| scope.upgrade())
            .map(OwnerScope)
            && let Err(_error) = old_scope.dispose()
        {
            let _ = pending_scope.dispose();
            return;
        }
        let old_nodes = between;
        if let Err(_error) =
            commit_range_nodes(&range.parent, &range.end, &old_nodes, pending_nodes)
        {
            let _ = pending_scope.dispose();
            return;
        }
        range.mounted_scope = Some(Rc::downgrade(&pending_scope.0));
    };
    let handle = if hydrating {
        solarix_reactivity::create_effect_deferred(callback)
    } else {
        solarix_reactivity::create_effect(callback)
    };
    if hydrating {
        handle.prime();
    }
    let registration = if hydrating {
        owner.register_hydration_effect(handle)
    } else {
        owner.register_effect(handle)
    };
    registration.map_err(|_| dom_error("dynamic range owner scope is disposed"))
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

/// Options for a direct DOM event listener.
///
/// v0.1.0 defaults are `capture = false`, `passive = false`, `once = false`.
/// Cancellation is always explicit in the handler; Solarix never calls
/// `preventDefault` or `stopPropagation` on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EventListenerOptions {
    /// Listen during the capture phase.
    pub capture: bool,
    /// The listener never calls `preventDefault`.
    pub passive: bool,
    /// The browser removes the listener after its first invocation.
    pub once: bool,
    /// Whether the handler is allowed to call `prevent_default`.
    pub prevent_default: bool,
    /// Whether the handler is configured to stop propagation.
    pub stop_propagation: bool,
}

type EventClosure = Closure<dyn FnMut(Event)>;

/// Owning handle for a direct DOM event listener.
///
/// The handle retains the `Closure`, the target, the event name and the
/// capture flag needed to remove the exact listener. Disposal is idempotent
/// and releases the closure; [`Drop`] performs the same removal on a
/// best-effort basis. `Closure::forget()` is never called.
pub struct EventListenerHandle {
    target: EventTarget,
    event: String,
    capture: bool,
    once: bool,
    fired_once: Rc<Cell<bool>>,
    disposed: Rc<Cell<bool>>,
    closure: RefCell<Option<EventClosure>>,
}

type DeferredListener = Box<dyn FnOnce(&OwnerScope) -> Result<(), JsValue>>;

impl EventListenerHandle {
    /// Removes the listener and releases its closure.
    ///
    /// Repeated calls succeed without touching the DOM. When the listener was
    /// registered with `once` and the browser already removed it, the handle
    /// only releases the closure. A DOM removal failure is returned, but the
    /// closure is still released.
    pub fn dispose(&self) -> Result<(), JsValue> {
        if self.disposed.replace(true) {
            return Ok(());
        }
        let closure = self.closure.borrow_mut().take();
        let mut removal = Ok(());
        if let Some(closure) = closure.as_ref()
            && !(self.once && self.fired_once.get())
        {
            let options = WebEventListenerOptions::new();
            options.set_capture(self.capture);
            removal = self
                .target
                .remove_event_listener_with_callback_and_event_listener_options(
                    &self.event,
                    closure.as_js_value().unchecked_ref(),
                    &options,
                );
        }
        drop(closure);
        removal
    }

    /// Returns the event name this listener was registered for.
    pub fn event(&self) -> &str {
        &self.event
    }

    /// Returns `true` when the browser already removed a `once` listener
    /// because it ran.
    pub fn fired_once(&self) -> bool {
        self.once && self.fired_once.get()
    }
}

impl fmt::Debug for EventListenerHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventListenerHandle")
            .field("event", &self.event)
            .field("capture", &self.capture)
            .field("once", &self.once)
            .field("fired_once", &self.fired_once())
            .field("disposed", &self.disposed.get())
            .finish()
    }
}

impl Drop for EventListenerHandle {
    fn drop(&mut self) {
        // Drop cannot report errors. Call `dispose()` to observe a removal
        // failure explicitly; the closure is released either way.
        let _ = self.dispose();
    }
}

fn event_target(node: &DomNode) -> Result<EventTarget, JsValue> {
    node.as_node()
        .dyn_ref::<EventTarget>()
        .cloned()
        .ok_or_else(|| dom_error("node is not an event target"))
}

/// Adds a direct DOM event listener with the default options
/// (`capture = false`, `passive = false`, `once = false`).
///
/// See [`add_event_listener_with_options`] for the full contract.
pub fn add_event_listener<F>(
    element: &DomNode,
    event: &str,
    handler: F,
) -> Result<EventListenerHandle, JsValue>
where
    F: FnMut(Event) + 'static,
{
    add_event_listener_with_options(element, event, EventListenerOptions::default(), handler)
}

/// Adds a direct DOM event listener and returns its owning handle.
///
/// The listener is attached to the exact node and does not use delegation.
/// The handler receives the native `web_sys::Event`; casts of
/// `event.target()` remain explicit and fallible in user code.
///
/// If the browser rejects the registration, the closure is dropped and the
/// error is returned.
pub fn add_event_listener_with_options<F>(
    element: &DomNode,
    event: &str,
    options: EventListenerOptions,
    handler: F,
) -> Result<EventListenerHandle, JsValue>
where
    F: FnMut(Event) + 'static,
{
    let target = event_target(element)?;
    add_event_listener_to_target(target, event, options, handler)
}

pub(crate) fn add_event_listener_to_target<F>(
    target: EventTarget,
    event: &str,
    options: EventListenerOptions,
    mut handler: F,
) -> Result<EventListenerHandle, JsValue>
where
    F: FnMut(Event) + 'static,
{
    if event.is_empty() {
        return Err(dom_error("event name must not be empty"));
    }
    if options.passive && options.prevent_default {
        return Err(dom_error("passive listeners cannot use prevent_default"));
    }
    let fired_once = Rc::new(Cell::new(false));
    let disposed = Rc::new(Cell::new(false));
    let fired_flag = Rc::clone(&fired_once);
    let disposed_flag = Rc::clone(&disposed);
    let once = options.once;

    let closure = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
        if disposed_flag.get() {
            return;
        }
        if once {
            fired_flag.set(true);
        }
        handler(event);
    });

    let add_options = AddEventListenerOptions::new();
    add_options.set_capture(options.capture);
    add_options.set_passive(options.passive);
    add_options.set_once(options.once);
    target.add_event_listener_with_callback_and_add_event_listener_options(
        event,
        closure.as_js_value().unchecked_ref(),
        &add_options,
    )?;

    Ok(EventListenerHandle {
        target,
        event: event.to_owned(),
        capture: options.capture,
        once,
        fired_once,
        disposed,
        closure: RefCell::new(Some(closure)),
    })
}

/// Registers a direct listener on a non-DOM-node target (for example the
/// window `popstate` event). During hydration the listener is deferred until
/// root validation activates it.
pub(crate) fn listen_on_target<F>(
    target: EventTarget,
    event: &str,
    owner: &OwnerScope,
    handler: F,
) -> Result<(), JsValue>
where
    F: FnMut(Event) + 'static,
{
    if hydration_in_progress() {
        let event = event.to_owned();
        owner
            .register_deferred_listener(move |owner| {
                let listener = add_event_listener_to_target(
                    target,
                    &event,
                    EventListenerOptions::default(),
                    handler,
                )?;
                owner
                    .register_listener(listener)
                    .map_err(|_| dom_error("listener owner scope is disposed"))
            })
            .map_err(|_| dom_error("listener owner scope is disposed"))?;
        return Ok(());
    }
    let listener =
        add_event_listener_to_target(target, event, EventListenerOptions::default(), handler)?;
    owner
        .register_listener(listener)
        .map_err(|_| dom_error("listener owner scope is disposed"))
}

// ---------------------------------------------------------------------------
// Owner scopes
// ---------------------------------------------------------------------------

/// Error returned when a resource or child scope is added to a scope that is
/// already disposing or disposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScopeDisposed;

impl fmt::Display for ScopeDisposed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("owner scope is disposed")
    }
}

impl std::error::Error for ScopeDisposed {}

/// Error returned by [`OwnerScope::dispose`] when a resource failed to clean
/// up. The scope still attempts every remaining resource.
pub enum ScopeDisposeError {
    /// `removeEventListener` returned an error. The listener closure was still
    /// released.
    ListenerRemoval(JsValue),
    /// A cleanup callback, listener closure or effect callback panicked while
    /// being disposed. The payload is the panic value.
    CleanupPanicked(Box<dyn Any + Send>),
}

impl fmt::Debug for ScopeDisposeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ListenerRemoval(error) => f.debug_tuple("ListenerRemoval").field(error).finish(),
            Self::CleanupPanicked(_) => f.write_str("CleanupPanicked(..)"),
        }
    }
}

impl fmt::Display for ScopeDisposeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ListenerRemoval(error) => {
                write!(f, "failed to remove an event listener: {error:?}")
            }
            Self::CleanupPanicked(_) => f.write_str("a cleanup callback panicked"),
        }
    }
}

impl std::error::Error for ScopeDisposeError {}

struct ScopeInner {
    disposed: bool,
    parent: Option<Weak<RefCell<ScopeInner>>>,
    contexts: Vec<(usize, Rc<dyn Any>)>,
    children: Vec<OwnerScope>,
    effects: Vec<EffectHandle>,
    hydration_effects: Vec<EffectHandle>,
    listeners: Vec<EventListenerHandle>,
    deferred_listeners: Vec<DeferredListener>,
    cleanups: Vec<Box<dyn FnOnce()>>,
}

impl Drop for ScopeInner {
    fn drop(&mut self) {
        // AGENTS §10: if disposal never ran (construction panic, handle dropped
        // without dispose), release every resource registered in the scope.
        // Explicit dispose() marks the scope first, so this path is idempotent.
        if self.disposed {
            return;
        }
        self.disposed = true;
        let children = std::mem::take(&mut self.children);
        let contexts = std::mem::take(&mut self.contexts);
        let listeners = std::mem::take(&mut self.listeners);
        let effects = std::mem::take(&mut self.effects);
        let hydration_effects = std::mem::take(&mut self.hydration_effects);
        let deferred_listeners = std::mem::take(&mut self.deferred_listeners);
        let cleanups = std::mem::take(&mut self.cleanups);

        for child in children {
            let _ = catch_unwind(AssertUnwindSafe(|| child.dispose()));
        }
        drop(contexts);
        for listener in listeners {
            let _ = catch_unwind(AssertUnwindSafe(|| listener.dispose()));
        }
        for effect in effects {
            let _ = catch_unwind(AssertUnwindSafe(|| effect.dispose()));
        }
        for effect in hydration_effects {
            let _ = catch_unwind(AssertUnwindSafe(|| effect.dispose()));
        }
        drop(deferred_listeners);
        let _ = run_cleanups(cleanups);
    }
}

thread_local! {
    static CURRENT_OWNER: RefCell<Option<OwnerScope>> = const { RefCell::new(None) };
}

/// Deterministic owner of effects, listeners, child scopes and cleanup
/// callbacks for one component or dynamic range.
///
/// Scopes form a downward ownership tree: a parent owns its children, and
/// children never hold strong references to their parent. Disposal follows
/// `MEMORY_LIFECYCLE_SPEC.md` §5:
///
/// 1. Mark the scope disposed and reject new registrations.
/// 2. Dispose child scopes depth-first.
/// 3. Dispose event listeners.
/// 4. Dispose effects.
/// 5. Run registered cleanup callbacks.
///
/// Every resource is attempted even when one cleanup fails or panics; the
/// first failure is returned by [`OwnerScope::dispose`]. Disposal is
/// idempotent.
#[derive(Clone)]
pub struct OwnerScope(Rc<RefCell<ScopeInner>>);

impl fmt::Debug for OwnerScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OwnerScope")
            .field("disposed", &self.is_disposed())
            .finish()
    }
}

impl Default for OwnerScope {
    fn default() -> Self {
        Self::new()
    }
}

impl OwnerScope {
    /// Creates an empty, active scope.
    pub fn new() -> Self {
        Self(Rc::new(RefCell::new(ScopeInner {
            disposed: false,
            parent: None,
            contexts: Vec::new(),
            children: Vec::new(),
            effects: Vec::new(),
            hydration_effects: Vec::new(),
            listeners: Vec::new(),
            deferred_listeners: Vec::new(),
            cleanups: Vec::new(),
        })))
    }

    /// Returns `true` once disposal has started.
    pub fn is_disposed(&self) -> bool {
        self.0.borrow().disposed
    }

    /// Returns `true` when both handles refer to the same owner scope.
    pub fn ptr_eq(&self, other: &OwnerScope) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn child_count(&self) -> usize {
        self.0.borrow().children.len()
    }

    fn dispose_children_from(&self, start: usize) {
        let children = {
            let mut inner = self.0.borrow_mut();
            if start >= inner.children.len() {
                Vec::new()
            } else {
                inner.children.drain(start..).collect::<Vec<_>>()
            }
        };
        for child in children {
            let _ = child.dispose();
        }
    }

    /// Creates a child scope owned by this scope.
    ///
    /// Returns [`ScopeDisposed`] when this scope is already disposing or
    /// disposed.
    pub fn child(&self) -> Result<OwnerScope, ScopeDisposed> {
        let mut inner = self.0.borrow_mut();
        if inner.disposed {
            return Err(ScopeDisposed);
        }
        let child = OwnerScope::new();
        child.0.borrow_mut().parent = Some(Rc::downgrade(&self.0));
        inner.children.push(child.clone());
        Ok(child)
    }

    /// Transfers ownership of an effect to this scope.
    ///
    /// When the scope is already disposed, the effect is disposed immediately
    /// and [`ScopeDisposed`] is returned.
    pub fn register_effect(&self, effect: EffectHandle) -> Result<(), ScopeDisposed> {
        let mut inner = self.0.borrow_mut();
        if inner.disposed {
            drop(inner);
            effect.dispose();
            return Err(ScopeDisposed);
        }
        inner.effects.push(effect);
        Ok(())
    }

    /// Registers an already-preflighted range effect. It is live immediately,
    /// but must not execute a second initial pass during hydration activation.
    pub fn register_hydration_effect(&self, effect: EffectHandle) -> Result<(), ScopeDisposed> {
        let mut inner = self.0.borrow_mut();
        if inner.disposed {
            drop(inner);
            effect.dispose();
            return Err(ScopeDisposed);
        }
        inner.hydration_effects.push(effect);
        Ok(())
    }

    /// Transfers ownership of an event listener to this scope.
    ///
    /// When the scope is already disposed, the listener is removed
    /// immediately and [`ScopeDisposed`] is returned.
    pub fn register_listener(&self, listener: EventListenerHandle) -> Result<(), ScopeDisposed> {
        let mut inner = self.0.borrow_mut();
        if inner.disposed {
            drop(inner);
            drop(listener);
            return Err(ScopeDisposed);
        }
        inner.listeners.push(listener);
        Ok(())
    }

    /// Defers listener attachment until the enclosing hydration transaction
    /// has completed structural validation.
    pub fn register_deferred_listener<F>(&self, listener: F) -> Result<(), ScopeDisposed>
    where
        F: FnOnce(&OwnerScope) -> Result<(), JsValue> + 'static,
    {
        let mut inner = self.0.borrow_mut();
        if inner.disposed {
            return Err(ScopeDisposed);
        }
        inner.deferred_listeners.push(Box::new(listener));
        Ok(())
    }

    /// Registers a callback that runs after child scopes, listeners and
    /// effects have been disposed.
    ///
    /// When the scope is already disposed the callback is rejected and
    /// dropped unexecuted.
    pub fn register_cleanup<F>(&self, cleanup: F) -> Result<(), ScopeDisposed>
    where
        F: FnOnce() + 'static,
    {
        let mut inner = self.0.borrow_mut();
        if inner.disposed {
            return Err(ScopeDisposed);
        }
        inner.cleanups.push(Box::new(cleanup));
        Ok(())
    }

    /// Stores a context value in this scope. The value is dropped when the
    /// scope is disposed and is visible to descendant scopes through
    /// [`OwnerScope::context_value`].
    pub fn set_context(&self, id: usize, value: Rc<dyn Any>) -> Result<(), ScopeDisposed> {
        let mut inner = self.0.borrow_mut();
        if inner.disposed {
            return Err(ScopeDisposed);
        }
        inner.contexts.push((id, value));
        Ok(())
    }

    /// Looks up a context value in this scope and then in its ancestors.
    pub fn context_value<T: Clone + 'static>(&self, id: usize) -> Option<T> {
        let mut current = Some(self.0.clone());
        while let Some(scope) = current {
            let (found, parent) = {
                let inner = scope.borrow();
                let found = inner
                    .contexts
                    .iter()
                    .rev()
                    .find(|(context_id, _)| *context_id == id)
                    .and_then(|(_, value)| value.downcast_ref::<T>().cloned());
                (found, inner.parent.clone())
            };
            if found.is_some() {
                return found;
            }
            current = parent.and_then(|weak| weak.upgrade());
        }
        None
    }

    /// Installs this scope as the current owner for the lifetime of the
    /// returned guard.
    ///
    /// The previous owner is restored when the guard drops, including during
    /// unwinding. Nested installations form a stack.
    pub fn install(&self) -> OwnerGuard {
        let previous = CURRENT_OWNER.with(|current| current.borrow_mut().replace(self.clone()));
        OwnerGuard { previous }
    }

    /// Returns the currently installed owner scope, if any.
    pub fn current() -> Option<OwnerScope> {
        CURRENT_OWNER.with(|current| current.borrow().clone())
    }

    /// Activates deferred effects/listeners after a successful hydration
    /// preflight. Child scopes are activated before their parent resources.
    pub fn activate(&self) -> Result<(), JsValue> {
        let children = self.0.borrow().children.clone();
        for child in children {
            child.activate()?;
        }

        let effect_count = self.0.borrow().effects.len();
        for index in 0..effect_count {
            let effect = self.0.borrow_mut().effects.remove(index);
            effect.activate();
            self.0.borrow_mut().effects.insert(index, effect);
        }

        let deferred = {
            let mut inner = self.0.borrow_mut();
            std::mem::take(&mut inner.deferred_listeners)
        };
        let mut first_error = None;
        for listener in deferred {
            if let Err(error) = listener(self)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Disposes the scope and every resource it owns.
    ///
    /// The first call marks the scope disposed, attempts every resource and
    /// returns the first failure, if any. Later calls do nothing and return
    /// `Ok(())`.
    pub fn dispose(&self) -> Result<(), ScopeDisposeError> {
        let (
            children,
            contexts,
            listeners,
            effects,
            hydration_effects,
            deferred_listeners,
            cleanups,
        ) = {
            let mut inner = self.0.borrow_mut();
            if inner.disposed {
                return Ok(());
            }
            inner.disposed = true;
            (
                std::mem::take(&mut inner.children),
                std::mem::take(&mut inner.contexts),
                std::mem::take(&mut inner.listeners),
                std::mem::take(&mut inner.effects),
                std::mem::take(&mut inner.hydration_effects),
                std::mem::take(&mut inner.deferred_listeners),
                std::mem::take(&mut inner.cleanups),
            )
        };

        let mut first_error: Option<ScopeDisposeError> = None;
        fn record(
            result: Result<(), ScopeDisposeError>,
            first_error: &mut Option<ScopeDisposeError>,
        ) {
            if let Err(error) = result
                && first_error.is_none()
            {
                *first_error = Some(error);
            }
        }

        for child in children {
            record(child.dispose(), &mut first_error);
        }
        for listener in listeners {
            match catch_unwind(AssertUnwindSafe(|| listener.dispose())) {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    record(
                        Err(ScopeDisposeError::ListenerRemoval(error)),
                        &mut first_error,
                    );
                }
                Err(payload) => {
                    record(
                        Err(ScopeDisposeError::CleanupPanicked(payload)),
                        &mut first_error,
                    );
                }
            }
        }
        drop(contexts);
        for effect in effects {
            if let Err(payload) = catch_unwind(AssertUnwindSafe(|| effect.dispose())) {
                record(
                    Err(ScopeDisposeError::CleanupPanicked(payload)),
                    &mut first_error,
                );
            }
        }
        for effect in hydration_effects {
            if let Err(payload) = catch_unwind(AssertUnwindSafe(|| effect.dispose())) {
                record(
                    Err(ScopeDisposeError::CleanupPanicked(payload)),
                    &mut first_error,
                );
            }
        }
        drop(deferred_listeners);
        if let Some(error) = run_cleanups(cleanups)
            && first_error.is_none()
        {
            first_error = Some(error);
        }

        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

/// Runs every cleanup callback, recording the first failure (if any) but
/// always attempting the remaining cleanups. Used both by [`OwnerScope::dispose`]
/// and by [`ScopeInner::drop`] so that cleanups run exactly once regardless of
/// how disposal is triggered.
fn run_cleanups(cleanups: Vec<Box<dyn FnOnce()>>) -> Option<ScopeDisposeError> {
    let mut first_error: Option<ScopeDisposeError> = None;
    for cleanup in cleanups {
        if let Err(payload) = catch_unwind(AssertUnwindSafe(cleanup)) {
            record_cleanup_error(
                Err(ScopeDisposeError::CleanupPanicked(payload)),
                &mut first_error,
            );
        }
    }
    first_error
}

fn record_cleanup_error(
    result: Result<(), ScopeDisposeError>,
    first_error: &mut Option<ScopeDisposeError>,
) {
    if let Err(error) = result
        && first_error.is_none()
    {
        *first_error = Some(error);
    }
}

/// Builds the explicit client error for an unsupported spread prop value type.
pub fn spread_type_error(attribute: &str) -> JsValue {
    dom_error(format!(
        "unsupported spread prop value type for `{attribute}`: expected bool, i32, String, or &'static str"
    ))
}

/// Installs a context value in `scope` for generated provider code.
pub fn install_context(scope: &OwnerScope, id: usize, value: Rc<dyn Any>) -> Result<(), JsValue> {
    scope
        .set_context(id, value)
        .map_err(|_| dom_error("context provider scope is disposed"))
}

/// RAII guard that restores the previously installed owner scope on drop.
pub struct OwnerGuard {
    previous: Option<OwnerScope>,
}

impl fmt::Debug for OwnerGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OwnerGuard").finish_non_exhaustive()
    }
}

impl Drop for OwnerGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        CURRENT_OWNER.with(|current| {
            *current.borrow_mut() = previous;
        });
    }
}

/// Injects or updates `<style data-solarix-css="key">` elements in the document `<head>`.
///
/// For each `(key, css)` pair in `styles` (in order):
/// - If a `<style data-solarix-css="key">` already exists with the same content, it is adopted (no change).
/// - If it exists with different content, its text content is updated (HMR case).
/// - If it doesn't exist, a new `<style>` element is created and appended to `<head>`.
///
/// After processing all pairs, any existing `<style data-solarix-css>` elements whose keys
/// are not in the provided list are removed from the document (pruning stale styles).
///
/// Returns `Err` if the document `<head>` cannot be accessed.
pub fn inject_styles(styles: &[(&str, &str)]) -> Result<(), JsValue> {
    let doc = document()?;
    let head = doc
        .query_selector("head")
        .map_err(|e| dom_error(format!("failed to query head: {e:?}")))?
        .ok_or_else(|| dom_error("document has no <head> element"))?;

    // Collect keys from the provided styles for pruning
    let provided_keys: std::collections::HashSet<&str> = styles.iter().map(|(k, _)| *k).collect();

    // Process each style in order
    for (key, css) in styles {
        // Look for existing style with this key
        let existing = find_style_by_key(&head, key)?;

        match existing {
            Some(style) => {
                // Check if content is the same
                let current_content = style.text_content().unwrap_or_default();
                if current_content == *css {
                    // Identical - adopt (no action needed)
                    continue;
                }
                // Different content - update (HMR case)
                style.set_text_content(Some(css));
            }
            None => {
                // Not found - create new style element
                let style = doc
                    .create_element("style")
                    .map_err(|e| dom_error(format!("failed to create style element: {e:?}")))?;
                style
                    .set_attribute("data-solarix-css", key)
                    .map_err(|e| dom_error(format!("failed to set data-solarix-css: {e:?}")))?;
                style.set_text_content(Some(css));
                head.append_child(&style)
                    .map_err(|e| dom_error(format!("failed to append style to head: {e:?}")))?;
            }
        }
    }

    // Prune stale styles: remove any style[data-solarix-css] whose key is not in provided_keys
    let mut to_remove = Vec::new();
    let mut child = head.first_child();
    while let Some(node) = child {
        child = node.next_sibling();
        let Ok(elem) = node.dyn_into::<Element>() else {
            continue;
        };
        if elem.tag_name().eq_ignore_ascii_case("style")
            && let Some(key) = elem.get_attribute("data-solarix-css")
            && !provided_keys.contains(key.as_str())
        {
            to_remove.push(elem);
        }
    }
    for elem in to_remove {
        let _ = head.remove_child(&elem);
    }

    Ok(())
}

fn find_style_by_key(head: &Element, key: &str) -> Result<Option<Element>, JsValue> {
    let mut child = head.first_child();
    while let Some(node) = child {
        child = node.next_sibling();
        let Ok(elem) = node.dyn_into::<Element>() else {
            continue;
        };
        if elem.tag_name().eq_ignore_ascii_case("style")
            && elem.get_attribute("data-solarix-css") == Some(key.to_owned())
        {
            return Ok(Some(elem));
        }
    }
    Ok(None)
}
