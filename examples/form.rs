use solarix::rsx;
use solarix_dom::DomNode;
use solarix_reactivity::create_signal;

#[allow(non_snake_case)]
pub fn Form() -> DomNode {
    let (name, set_name) = create_signal(String::new());
    let input_name = name.clone();
    let greeting_name = name.clone();
    rsx! {
        <form>
            <input value={input_name.get()} onInput={move |_event| {
                set_name.set(String::from("updated"));
            }} />
            <p>Hello, {greeting_name.get()}</p>
        </form>
    }
}
