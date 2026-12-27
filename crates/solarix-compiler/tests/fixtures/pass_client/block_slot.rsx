use solarix_dom::DomNode;

pub fn Block() -> DomNode {
    <section>{{ let value = 1; <p>{value}</p> }}</section>
}
