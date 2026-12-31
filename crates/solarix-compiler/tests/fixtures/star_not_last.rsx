// The * fallback route must be the last child
<Router>
    <Route path="*" page={NotFound} />
    <Route path="/about" page={About} />
</Router>