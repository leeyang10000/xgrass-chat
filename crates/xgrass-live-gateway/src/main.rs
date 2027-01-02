use xgrass_live_gateway::{router, GatewayConfig, GatewayState};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let token = std::env::var("XGRASS_LIVE_GATEWAY_TOKEN").unwrap_or_else(|_| {
        tracing::warn!("XGRASS_LIVE_GATEWAY_TOKEN is unset; refusing to listen");
        String::new()
    });
    if token.len() < 16 {
        panic!("XGRASS_LIVE_GATEWAY_TOKEN must be set to a long random value");
    }
    let bind =
        std::env::var("XGRASS_LIVE_GATEWAY_BIND").unwrap_or_else(|_| "127.0.0.1:8787".into());
    let app = router(GatewayState::new(GatewayConfig { admin_token: token }));
    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .expect("bind live gateway");
    tracing::info!("xgrass-live-gateway listening on {bind}");
    axum::serve(listener, app)
        .await
        .expect("serve live gateway");
}
