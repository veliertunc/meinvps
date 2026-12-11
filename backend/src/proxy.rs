//! Generates the Caddy reverse-proxy config from the database. Caddy runs with
//! `--watch` on a shared volume, so writing the file is enough to reload it;
//! its admin API stays on localhost inside the Caddy container.

use std::path::PathBuf;

use serde_json::{json, Value};
use sqlx::PgPool;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::{
    docker,
    error::{AppError, AppResult},
};

pub struct Proxy {
    path: PathBuf,
    lock: Mutex<()>,
    http_port: u16,
    https_port: u16,
    acme_email: Option<String>,
}

#[derive(sqlx::FromRow)]
struct RouteRow {
    server_id: Uuid,
    port: i32,
    name: String,
    provider: String,
}

impl Proxy {
    pub fn new(path: PathBuf, http_port: u16, https_port: u16, acme_email: Option<String>) -> Self {
        Proxy {
            path,
            lock: Mutex::new(()),
            http_port,
            https_port,
            acme_email,
        }
    }

    /// Public URL of a site. Local (`*.localhost`) sites are served over plain HTTP.
    pub fn site_url(&self, domain: &str, local: bool) -> String {
        match (local, self.http_port, self.https_port) {
            (true, 80, _) => format!("http://{domain}"),
            (true, p, _) => format!("http://{domain}:{p}"),
            (false, _, 443) => format!("https://{domain}"),
            (false, _, p) => format!("https://{domain}:{p}"),
        }
    }

    /// Rebuild the proxy config from every website that should be routed.
    pub async fn apply(&self, db: &PgPool) -> AppResult<()> {
        let _guard = self.lock.lock().await;

        let rows: Vec<RouteRow> = sqlx::query_as(
            "SELECT w.server_id, w.port, d.name, d.provider \
             FROM websites w JOIN domains d ON d.id = w.domain_id \
             WHERE w.status IN ('configuring_proxy', 'live') ORDER BY d.name",
        )
        .fetch_all(db)
        .await?;

        let mut routes: Vec<Value> = Vec::new();
        let mut local_hosts: Vec<String> = Vec::new();
        for r in &rows {
            let local = r.provider == "local";
            let hosts = if local {
                local_hosts.push(r.name.clone());
                vec![r.name.clone()]
            } else {
                vec![r.name.clone(), format!("www.{}", r.name)]
            };
            routes.push(json!({
                "match": [{ "host": hosts }],
                "handle": [{
                    "handler": "reverse_proxy",
                    "upstreams": [{ "dial": format!("{}:{}", docker::container_name(r.server_id), r.port) }]
                }],
                "terminal": true
            }));
        }
        routes.push(json!({
            "handle": [{
                "handler": "static_response",
                "status_code": 404,
                "body": "No website is configured for this domain.\n"
            }]
        }));

        let mut server = json!({ "listen": [":80", ":443"], "routes": routes });
        if !local_hosts.is_empty() {
            server["automatic_https"] = json!({ "skip": local_hosts });
        }
        let mut config = json!({
            "admin": { "listen": "localhost:2019" },
            "apps": { "http": { "servers": { "sites": server } } }
        });
        if let Some(email) = &self.acme_email {
            config["apps"]["tls"] = json!({
                "automation": { "policies": [{ "issuers": [{ "module": "acme", "email": email }] }] }
            });
        }

        let body = serde_json::to_vec_pretty(&config)
            .map_err(|e| AppError::Internal(format!("proxy config: {e}")))?;
        if let Some(dir) = self.path.parent() {
            tokio::fs::create_dir_all(dir)
                .await
                .map_err(|e| AppError::Internal(format!("proxy config dir: {e}")))?;
        }
        // Write-then-rename so Caddy never reads a half-written file.
        let tmp = self.path.with_extension("json.tmp");
        tokio::fs::write(&tmp, body)
            .await
            .map_err(|e| AppError::Internal(format!("write proxy config: {e}")))?;
        tokio::fs::rename(&tmp, &self.path)
            .await
            .map_err(|e| AppError::Internal(format!("install proxy config: {e}")))?;

        tracing::info!("proxy config updated ({} site(s))", rows.len());
        Ok(())
    }
}
