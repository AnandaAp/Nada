use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nada_server::http::{
    build_router_with_options, parse_cors_origins, parse_hsts_flag, AppState, CorsMode,
    RouterOptions,
};
use nada_server::{resolve_storage_dir, Backend};

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);

fn resolve_tls_paths(
    cert_raw: Option<&str>,
    key_raw: Option<&str>,
) -> Result<Option<(PathBuf, PathBuf)>, String> {
    let cert = cert_raw.map(str::trim).filter(|s| !s.is_empty());
    let key = key_raw.map(str::trim).filter(|s| !s.is_empty());
    match (cert, key) {
        (None, None) => Ok(None),
        (Some(c), Some(k)) => Ok(Some((PathBuf::from(c), PathBuf::from(k)))),
        _ => Err("Both NADA_TLS_CERT and NADA_TLS_KEY must be set to enable TLS.".to_string()),
    }
}

#[cfg(unix)]
fn warn_if_key_world_readable(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.permissions().mode() & 0o004 != 0 {
            eprintln!(
                "[nada-server] WARNING: NADA_TLS_KEY file is world-readable; consider chmod 600."
            );
        }
    }
}

#[cfg(not(unix))]
fn warn_if_key_world_readable(_path: &std::path::Path) {}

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
        let tls_paths = resolve_tls_paths(
            std::env::var("NADA_TLS_CERT").ok().as_deref(),
            std::env::var("NADA_TLS_KEY").ok().as_deref(),
        )
        .expect("Invalid TLS configuration");
        let tls_enabled = tls_paths.is_some();

        let cors_mode = parse_cors_origins(std::env::var("NADA_CORS_ORIGIN").ok().as_deref())
            .expect("Invalid NADA_CORS_ORIGIN configuration");
        let hsts_requested = parse_hsts_flag(std::env::var("NADA_HSTS").ok().as_deref());
        let hsts_enabled = if hsts_requested && !tls_enabled {
            eprintln!("[nada-server] WARNING: NADA_HSTS ignored because TLS is not enabled.");
            false
        } else {
            hsts_requested
        };

        let scheme = if tls_enabled { "https" } else { "http" };
        let has_auth = auth_token.as_deref().is_some_and(|t| !t.trim().is_empty());

        eprintln!(
            "[nada-server] starting v{} on {}://{} (workers={}, storage={})",
            env!("CARGO_PKG_VERSION"),
            scheme,
            bind_addr,
            workers,
            storage_dir.display()
        );
        if has_auth {
            eprintln!("[nada-server] Bearer auth enabled for /api/*");
        }
        if !bind_addr.ip().is_loopback() {
            if !has_auth {
                eprintln!(
                    "[nada-server] WARNING: listening on non-loopback address without NADA_AUTH_TOKEN."
                );
            }
            if !tls_enabled {
                eprintln!(
                    "[nada-server] WARNING: listening on non-loopback address without TLS (use NADA_TLS_CERT/NADA_TLS_KEY, a reverse proxy, or an encrypted tunnel)."
                );
            }
            if matches!(cors_mode, CorsMode::Any) {
                eprintln!(
                    "[nada-server] WARNING: NADA_CORS_ORIGIN=* is enabled on a non-loopback address."
                );
            }
        }
        if let Some(ref dir) = web_dir {
            eprintln!(
                "[nada-server] serving Web-UI static assets from {}",
                dir.display()
            );
        }

        let backend = Arc::new(
            Backend::init_with_runtime(storage_dir, tokio::runtime::Handle::current())
                .expect("Failed to initialize Nada backend"),
        );

        let state = AppState::new(backend, auth_token);
        let app = build_router_with_options(
            state,
            web_dir,
            RouterOptions {
                cors: cors_mode,
                hsts_enabled,
            },
        );

        let handle = axum_server::Handle::new();
        let sd_handle = handle.clone();
        tokio::spawn(async move {
            shutdown_signal().await;
            sd_handle.graceful_shutdown(Some(SHUTDOWN_TIMEOUT));
        });

        if let Some((cert_path, key_path)) = tls_paths {
            let _ = rustls::crypto::ring::default_provider().install_default();
            warn_if_key_world_readable(&key_path);
            let tls_cfg = axum_server::tls_rustls::RustlsConfig::from_pem_file(
                &cert_path, &key_path,
            )
            .await
            .expect("Failed to load PEM files specified by NADA_TLS_CERT / NADA_TLS_KEY");
            eprintln!(
                "[nada-server] listening on https://{} (rustls TLS 1.2/1.3)",
                bind_addr
            );
            axum_server::bind_rustls(bind_addr, tls_cfg)
                .handle(handle)
                .serve(app.into_make_service())
                .await
                .expect("HTTPS server error");
        } else {
            eprintln!("[nada-server] listening on http://{}", bind_addr);
            axum_server::bind(bind_addr)
                .handle(handle)
                .serve(app.into_make_service())
                .await
                .expect("HTTP server error");
        }
    });
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut sigterm =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("Failed to install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = sigterm.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
    eprintln!("[nada-server] shutting down...");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_tls_paths_validates_pairs_and_empty_values() {
        assert_eq!(resolve_tls_paths(None, None).unwrap(), None);
        assert_eq!(resolve_tls_paths(Some(""), Some("   ")).unwrap(), None);
        assert!(resolve_tls_paths(Some("/path/to/cert.pem"), None).is_err());
        assert!(resolve_tls_paths(None, Some("/path/to/key.pem")).is_err());
        assert!(resolve_tls_paths(Some("/path/to/cert.pem"), Some("  ")).is_err());
        let ok = resolve_tls_paths(Some(" /path/to/cert.pem "), Some("/path/to/key.pem"))
            .unwrap()
            .unwrap();
        assert_eq!(ok.0, PathBuf::from("/path/to/cert.pem"));
        assert_eq!(ok.1, PathBuf::from("/path/to/key.pem"));
    }
}
