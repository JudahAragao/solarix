#[cfg(target_arch = "wasm32")]
use solarix::DomNode;
#[cfg(not(target_arch = "wasm32"))]
type DomNode = String;
use solarix::Children;
use solarix::reactivity::create_signal;
use solarix::rsx;

pub struct ShellProps {
    pub children: Children,
}

#[allow(non_snake_case, unused_variables)]
pub fn Shell(props: ShellProps) -> DomNode {
    rsx! { <section class="shell">{props.children}</section> }
}

#[allow(non_snake_case, unused_variables)]
pub fn Page() -> DomNode {
    let (count, set_count) = create_signal(0_i32);
    let conditional_count = count.clone();
    rsx! {
        <main>
            <h1>Solarix</h1>
            <Shell><p>Inside</p></Shell>
            <p>{count.get()}</p>
            {if conditional_count.get() > 0 {
                rsx! { <aside>Active</aside> }
            } else {
                rsx! { <small>Idle</small> }
            }}
            <button onClick={move |_| set_count.update(|value| *value += 1)}>Add</button>
        </main>
    }
}
