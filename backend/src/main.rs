mod auth;
mod docker;
mod domains;
mod error;
mod handlers;
mod models;
mod proxy;
mod registrar;
mod websites;

use std::{net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use axum::{
    routing::{delete, get, post},
    Router,
};
use bollard::Docker;
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower_http::{cors::CorsLayer, trace::TraceLayer};
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub docker: Docker,
    pub jwt_secret: Arc<String>,
    pub vps_network: Arc<String>,
    pub max_servers_per_user: i64,
    pub registrar: Arc<registrar::Registrar>,
    pub proxy: Arc<proxy::Proxy>,
    /// Public IPv4 of the host; DNS A records point here.
    pub public_ip: Option<Arc<str>>,
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

async fn connect_db(url: &str) -> PgPool {
    let mut attempt = 0;
    loop {
        attempt += 1;
        match PgPoolOptions::new().max_connections(10).connect(url).await {
            Ok(pool) => return pool,
            Err(e) if attempt < 30 => {
                tracing::warn!("database not ready (attempt {attempt}): {e}");
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            Err(e) => panic!("could not connect to database: {e}"),
        }
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=info".into()),
        )
        .init();

    let database_url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
    let jwt_secret = std::env::var("JWT_SECRET").expect("JWT_SECRET must be set");
    if jwt_secret.len() < 32 {
        panic!("JWT_SECRET must be at least 32 characters");
    }
    let vps_network = env_or("VPS_NETWORK", "meinvps-vps-net");
    let max_servers_per_user: i64 = env_or("MAX_SERVERS_PER_USER", "5").parse().unwrap_or(5);
    let registrar = registrar::Registrar::from_env().unwrap_or_else(|e| panic!("{e}"));
    let public_ip = std::env::var("PUBLIC_IP")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let acme_email = std::env::var("ACME_EMAIL")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let proxy = proxy::Proxy::new(
        PathBuf::from(env_or("PROXY_CONFIG_PATH", "/data/proxy/caddy.json")),
        env_or("PROXY_HTTP_PORT", "80")
            .parse()
            .expect("invalid PROXY_HTTP_PORT"),
        env_or("PROXY_HTTPS_PORT", "443")
            .parse()
            .expect("invalid PROXY_HTTPS_PORT"),
        acme_email,
    );
    let bind: SocketAddr = env_or("BIND_ADDR", "0.0.0.0:8080")
        .parse()
        .expect("invalid BIND_ADDR");

    let db = connect_db(&database_url).await;
    sqlx::migrate!("./migrations")
        .run(&db)
        .await
        .expect("migrations failed");
    tracing::info!("database ready, migrations applied");

    let docker = Docker::connect_with_local_defaults().expect("cannot connect to docker");
    match docker.version().await {
        Ok(v) => tracing::info!("connected to docker {}", v.version.unwrap_or_default()),
        Err(e) => panic!("docker daemon unreachable: {e}"),
    }
    docker::ensure_network(&docker, &vps_network)
        .await
        .expect("cannot ensure VPS network");

    let state = AppState {
        db,
        docker,
        jwt_secret: Arc::new(jwt_secret),
        vps_network: Arc::new(vps_network),
        max_servers_per_user,
        registrar: Arc::new(registrar),
        proxy: Arc::new(proxy),
        public_ip: public_ip.map(Arc::from),
    };
    tracing::info!("domain registrar: {}", state.registrar.provider());

    websites::recover_interrupted(&state)
        .await
        .expect("recover website jobs");
    state
        .proxy
        .apply(&state.db)
        .await
        .expect("cannot write reverse proxy config");

    let api = Router::new()
        .route("/health", get(handlers::health))
        .route("/plans", get(handlers::list_plans))
        .route("/images", get(handlers::list_images))
        .route("/auth/register", post(handlers::register))
        .route("/auth/login", post(handlers::login))
        .route("/me", get(handlers::me))
        .route(
            "/servers",
            get(handlers::list_servers).post(handlers::create_server),
        )
        .route(
            "/servers/{id}",
            get(handlers::get_server).delete(handlers::delete_server),
        )
        .route("/servers/{id}/start", post(handlers::start_server))
        .route("/servers/{id}/stop", post(handlers::stop_server))
        .route("/servers/{id}/restart", post(handlers::restart_server))
        .route("/servers/{id}/stats", get(handlers::server_stats))
        .route("/servers/{id}/exec", post(handlers::server_exec))
        .route("/registrar", get(domains::registrar_info))
        .route(
            "/domains",
            get(domains::list_domains).post(domains::register_domain),
        )
        .route("/domains/check", get(domains::check_domain))
        .route("/domains/external", post(domains::add_external_domain))
        .route("/domains/{id}", delete(domains::delete_domain))
        .route(
            "/websites",
            get(websites::list_websites).post(websites::create_website),
        )
        .route(
            "/websites/{id}",
            get(websites::get_website).delete(websites::delete_website),
        )
        .route("/websites/{id}/retry", post(websites::retry_website))
        .route(
            "/websites/{id}/files",
            get(websites::read_file).put(websites::write_file),
        );

    let app = Router::new()
        .nest("/api", api)
        .layer(TraceLayer::new_for_http())
        .layer(CorsLayer::permissive())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .expect("bind failed");
    tracing::info!("meinvps API listening on http://{bind}");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("server error");
}
