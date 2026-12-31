// Duplicate route paths are not allowed
<Router>
    <Route path="/about" page={About} />
    <Route path="/about" page={About2} />
</Router>