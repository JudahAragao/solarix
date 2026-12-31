// Guard must be fn() -> Option<&'static str>
fn bad_guard() -> bool { true }
<Router>
    <Route path="/dashboard" page={Dashboard} guard={bad_guard} />
</Router>