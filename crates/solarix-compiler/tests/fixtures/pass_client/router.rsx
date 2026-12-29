use solarix_dom::DomNode;

pub fn Home() -> DomNode {
    DomNode::from_text("Home")
}

pub fn About() -> DomNode {
    <p>About</p>
}

fn require_auth() -> Option<&'static str> {
    None
}

pub fn App() -> DomNode {
    <main>
        <Router>
            <Route path="/" page={Home} />
            <Route path="/about" page={About} guard={require_auth} scroll={true} />
            <Route path="*" page={Home} />
        </Router>
        <Link href="/about">About</Link>
    </main>
}
