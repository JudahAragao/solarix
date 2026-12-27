use solarix_dom::DomNode;
use solarix_reactivity::ReadSignal;
use std::rc::Rc;

pub struct AppProps {
    pub title: ReadSignal<String>,
    pub show: bool,
    pub items: ReadSignal<Rc<Vec<String>>>,
}

pub struct CardProps {
    pub children: solarix_dom::Children,
}

pub fn Card(_: CardProps) -> DomNode {
    panic!("fixture component is never executed during compilation")
}

pub fn App(props: AppProps) -> DomNode {
    let title_for_card = props.title.clone();
    let title_for_section = props.title.clone();
    let items_for_list = props.items.clone();
    <main>
        <Card><p>{title_for_card.get()}</p></Card>
        {if props.show {
            let items_for_range = items_for_list.clone();
            <ul>{items_for_range.get().as_ref().clone().into_iter().map(|item| <li>{item.clone()}</li>)}</ul>
        } else {
            <p>empty</p>
        }}
        <section><p>{title_for_section.get()}<b /></p></section>
    </main>
}
