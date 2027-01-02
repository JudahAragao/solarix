use solarix::rsx;
use solarix_dom::DomNode;
use solarix_reactivity::create_signal;

#[allow(non_snake_case)]
pub fn Counter() -> DomNode {
    let (count, set_count) = create_signal(0_i32);
    rsx! {
        <div class="counter">
            <p>{count.get()}</p>
            <button onClick={move |_| set_count.update(|value| *value += 1)}>Add</button>
        </div>
    }
}
