use solarix_example_server::router;

#[tokio::main]
async fn main() {
    let app = router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000")
        .await
        .expect("bind server");
    axum::serve(listener, app).await.expect("serve application");
}
