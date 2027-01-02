use solarix::rsx;

#[allow(non_snake_case)]
pub fn Page() -> String {
    rsx! {
        <main><h1>Solarix</h1><p>{42}</p></main>
    }
}
