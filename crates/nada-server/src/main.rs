use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use nada_server::http::{build_router, AppState};
use nada_server::{resolve_storage_dir, Backend};

fn main() {
    let workers: usize = std::env::var("NADA_WORKERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&n| n >= 1 && n <= 16)
        .unwrap_or(2);

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .enable_all()
        .build()
        .expect("Failed to build Tokio runtime");

    rt.block_on(async {
        let bind_addr: SocketAddr = std::env::var("NADA_BIND")
            .unwrap_or_else(|_| "127.0.0.1:8787".to_string())
            .parse()
            .expect("Invalid NADA_BIND address (expected host:port, e.g. 127.0.0.1:8787)");

        let storage_dir = resolve_storage_dir();
        let auth_token = std::env::var("NADA_AUTH_TOKEN").ok();
        let web_dir = std::env::var("NADA_WEB_DIR").ok().map(PathBuf::from);

        eprintln!(
            "[nada-server] starting v{} on http://{} (workers={}, storage={})",
            env!("CARGO_PKG_VERSION"),
            bind_addr,
            workers,
            storage_dir.display()
        );
        if auth_token.as_deref().is_some_and(|t| !t.trim().is_empty()) {
            eprintln!("[nada-server] Bearer auth enabled for /api/*");
        }
        if let Some(ref dir) = web_dir {
            eprintln!("[nada-server] serving Web-UI static assets from {}", dir.display());
        }

        let backend = Arc::new(
            Backend::init_with_runtime(storage_dir, tokio::runtime::Handle::current())
                .expect("Failed to initialize Nada backend"),
        );

        let state = AppState::new(backend, auth_token);
        let app = build_router(state, web_dir);

        let listener = tokio::net::TcpListener::bind(bind_addr)
            .await
            .expect("Failed to bind NADA_BIND address");
        eprintln!("[nada-server] listening on http://{}", bind_addr);

        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown_signal())
            .await
            .expect("Server error");
    });
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    eprintln!("[nada-server] shutting down...");
}
