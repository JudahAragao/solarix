use std::rc::Rc;
use solarix_dom::DomNode;

#[derive(Clone)]
pub struct Todo {
    pub text: String,
    pub completed: bool,
}

pub struct TodoListProps {
    pub items: Rc<Vec<Todo>>,
}

#[allow(non_snake_case)]
pub fn TodoList(props: TodoListProps) -> DomNode {
    <ul>
        {props.items.as_ref().clone().into_iter().map(move |item| {
            let class = if item.completed { "done" } else { "" };
            let text = Rc::new(item.text);
            <li class={class}>{text.as_str()}</li>
        })}
    </ul>
}
