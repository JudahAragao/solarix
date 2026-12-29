pub fn Home() -> String {
    String::from("Home")
}

pub fn About() -> String {
    <p>About</p>
}

fn guard() -> Option<&'static str> {
    None
}

pub fn App() -> String {
    <main>
        <Router>
            <Route path="/" page={Home} />
            <Route path="/about" page={About} guard={guard} scroll={true} />
            <Route path="/post/:id" page={Home} />
            <Route path="*" page={Home} />
        </Router>
        <Link href="/about">About</Link>
    </main>
}
