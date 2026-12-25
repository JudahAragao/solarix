#[cfg(target_arch = "wasm32")]
use solarix_dom::DomNode;
#[cfg(not(target_arch = "wasm32"))]
use solarix_ssr::Children;
#[cfg(target_arch = "wasm32")]
use solarix_dom::Children;
#[cfg(not(target_arch = "wasm32"))]
type DomNode = String;
use solarix_reactivity::create_signal;

pub struct ShellProps {
    pub children: Children,
}

#[allow(non_snake_case, unused_variables)]
pub fn Shell(props: ShellProps) -> DomNode {
    <section class="shell">{props.children}</section>
}

#[allow(non_snake_case, unused_variables)]
pub fn Page() -> DomNode {
    let (count, set_count) = create_signal(0_i32);
    let conditional_count = count.clone();
    <main>
        <h1>Solarix</h1>
        <Shell><p>Inside</p></Shell>
        <p>{count.get()}</p>
        {if conditional_count.get() > 0 {
            <aside>Active</aside>
        } else {
            <small>Idle</small>
        }}
        <button onClick={move |_| set_count.update(|value| *value += 1)}>Add</button>
    </main>
}
