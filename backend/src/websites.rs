//! Websites: a domain routed to a VPS. Creating one runs a background setup
//! job: register domain -> install nginx -> deploy starter page -> DNS ->
//! reverse proxy -> live. Each step is recorded in `websites.status`.

use std::time::Duration;

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::AuthUser,
    docker,
    domains::{self, Domain, DOMAIN_COLUMNS},
    error::{AppError, AppResult},
    registrar::normalize_domain,
    AppState,
};

const INSTALL_TIMEOUT: Duration = Duration::from_secs(600);
const FILE_TIMEOUT: Duration = Duration::from_secs(30);
const WEB_ROOT: &str = "/var/www/site";
const MAX_FILE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct WebsiteRow {
    pub id: Uuid,
    pub server_id: Uuid,
    pub server_name: String,
    pub domain_id: Uuid,
    pub domain: String,
    pub domain_provider: String,
    pub domain_status: String,
    pub stack: String,
    pub port: i32,
    pub status: String,
    pub error: Option<String>,
    pub failed_step: Option<String>,
    pub dns_note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct Website {
    #[serde(flatten)]
    pub row: WebsiteRow,
    pub url: String,
}

const WEBSITE_SELECT: &str = "SELECT w.id, w.server_id, s.name AS server_name, w.domain_id, \
    d.name AS domain, d.provider AS domain_provider, d.status AS domain_status, w.stack, w.port, \
    w.status, w.error, w.failed_step, w.dns_note, w.created_at \
    FROM websites w JOIN servers s ON s.id = w.server_id JOIN domains d ON d.id = w.domain_id";

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DomainMode {
    /// A domain already in the user's account.
    Existing,
    /// Register it now through the configured registrar.
    Register,
    /// A domain the user owns elsewhere; they manage DNS themselves.
    External,
}

#[derive(Deserialize)]
pub struct CreateWebsite {
    pub server_id: Uuid,
    pub domain: String,
    pub domain_mode: DomainMode,
    #[serde(default = "one")]
    pub years: i32,
    #[serde(default)]
    pub accept_charge: bool,
    /// "static" (managed nginx) or "app" (proxy to `port` inside the VPS).
    pub stack: String,
    pub port: Option<i32>,
}

fn one() -> i32 {
    1
}

#[derive(Deserialize)]
pub struct FileQuery {
    #[serde(default = "default_path")]
    pub path: String,
}

#[derive(Deserialize)]
pub struct FileBody {
    #[serde(default = "default_path")]
    pub path: String,
    pub content: String,
}

#[derive(Serialize)]
pub struct FileContent {
    pub path: String,
    pub content: String,
}

fn default_path() -> String {
    "index.html".into()
}

fn to_view(st: &AppState, row: WebsiteRow) -> Website {
    let url = st
        .proxy
        .site_url(&row.domain, row.domain_provider == "local");
    Website { row, url }
}

async fn fetch_owned(st: &AppState, user: &AuthUser, id: Uuid) -> AppResult<WebsiteRow> {
    sqlx::query_as::<_, WebsiteRow>(&format!(
        "{WEBSITE_SELECT} WHERE w.id = $1 AND w.user_id = $2"
    ))
    .bind(id)
    .bind(user.id)
    .fetch_optional(&st.db)
    .await?
    .ok_or(AppError::NotFound)
}

// ---------------------------------------------------------------- handlers

pub async fn list_websites(
    State(st): State<AppState>,
    user: AuthUser,
) -> AppResult<Json<Vec<Website>>> {
    let rows = sqlx::query_as::<_, WebsiteRow>(&format!(
        "{WEBSITE_SELECT} WHERE w.user_id = $1 ORDER BY w.created_at DESC"
    ))
    .bind(user.id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows.into_iter().map(|r| to_view(&st, r)).collect()))
}

pub async fn get_website(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Website>> {
    Ok(Json(to_view(&st, fetch_owned(&st, &user, id).await?)))
}

pub async fn create_website(
    State(st): State<AppState>,
    user: AuthUser,
    Json(req): Json<CreateWebsite>,
) -> AppResult<(StatusCode, Json<Website>)> {
    // Server must belong to the user.
    let server: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM servers WHERE id = $1 AND user_id = $2")
            .bind(req.server_id)
            .bind(user.id)
            .fetch_optional(&st.db)
            .await?;
    if server.is_none() {
        return Err(AppError::BadRequest("unknown server".into()));
    }

    let port = match req.stack.as_str() {
        "static" => 80,
        "app" => match req.port {
            Some(p) if (1..=65535).contains(&p) => p,
            _ => {
                return Err(AppError::BadRequest(
                    "app websites need a port (1-65535)".into(),
                ))
            }
        },
        _ => {
            return Err(AppError::BadRequest(
                "stack must be 'static' or 'app'".into(),
            ))
        }
    };

    let name = normalize_domain(&req.domain)?;
    let domain: Domain = match req.domain_mode {
        DomainMode::Existing => sqlx::query_as::<_, Domain>(&format!(
            "SELECT {DOMAIN_COLUMNS} FROM domains WHERE name = $1 AND user_id = $2"
        ))
        .bind(&name)
        .bind(user.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::BadRequest(format!("{name} is not in your account")))?,
        DomainMode::Register => {
            domains::reserve_for_registration(&st, &user, &name, req.years, req.accept_charge)
                .await?
        }
        DomainMode::External => {
            let res = sqlx::query_as::<_, Domain>(&format!(
                "INSERT INTO domains (id, user_id, name, provider, status) \
                 VALUES ($1, $2, $3, 'external', 'registered') RETURNING {DOMAIN_COLUMNS}"
            ))
            .bind(Uuid::new_v4())
            .bind(user.id)
            .bind(&name)
            .fetch_one(&st.db)
            .await;
            match res {
                Ok(d) => d,
                Err(sqlx::Error::Database(db)) if db.code().as_deref() == Some("23505") => {
                    return Err(AppError::Conflict(format!(
                        "{name} is already in use on this panel"
                    )))
                }
                Err(e) => return Err(e.into()),
            }
        }
    };

    let id = Uuid::new_v4();
    let res = sqlx::query(
        "INSERT INTO websites (id, user_id, server_id, domain_id, stack, port) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(user.id)
    .bind(req.server_id)
    .bind(domain.id)
    .bind(&req.stack)
    .bind(port)
    .execute(&st.db)
    .await;
    if let Err(sqlx::Error::Database(db)) = &res {
        if db.code().as_deref() == Some("23505") {
            return Err(AppError::Conflict(format!("{name} already has a website")));
        }
    }
    res?;

    tokio::spawn(run_setup(st.clone(), id));
    let row = fetch_owned(&st, &user, id).await?;
    Ok((StatusCode::ACCEPTED, Json(to_view(&st, row))))
}

pub async fn retry_website(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<(StatusCode, Json<Website>)> {
    let row = fetch_owned(&st, &user, id).await?;
    if row.status != "error" && row.status != "live" {
        return Err(AppError::Conflict("setup is already running".into()));
    }
    set_status(&st, id, "pending").await?;
    tokio::spawn(run_setup(st.clone(), id));
    let row = fetch_owned(&st, &user, id).await?;
    Ok((StatusCode::ACCEPTED, Json(to_view(&st, row))))
}

pub async fn delete_website(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    fetch_owned(&st, &user, id).await?;
    sqlx::query("DELETE FROM websites WHERE id = $1")
        .bind(id)
        .execute(&st.db)
        .await?;
    st.proxy.apply(&st.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Resolve a user-supplied path to an absolute path inside the web root.
fn site_path(raw: &str) -> AppResult<String> {
    let rel = raw.trim().trim_start_matches('/');
    let ok = !rel.is_empty()
        && rel.len() <= 200
        && rel
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
        && rel
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c));
    if !ok {
        return Err(AppError::BadRequest(
            "path must be relative, use letters, digits, '.', '_', '-' and '/', and not contain '..'"
                .into(),
        ));
    }
    Ok(format!("{WEB_ROOT}/{rel}"))
}

/// Container of a static website whose server is running.
async fn static_site_container(st: &AppState, row: &WebsiteRow) -> AppResult<String> {
    if row.stack != "static" {
        return Err(AppError::BadRequest(
            "file editing is only available for static websites".into(),
        ));
    }
    let (cid,): (Option<String>,) =
        sqlx::query_as("SELECT container_id FROM servers WHERE id = $1")
            .bind(row.server_id)
            .fetch_one(&st.db)
            .await?;
    let cid = cid.ok_or_else(|| AppError::Conflict("server is not provisioned".into()))?;
    let (status, _) = docker::inspect(&st.docker, &cid, &st.vps_network).await?;
    if status != "running" {
        return Err(AppError::Conflict("server must be running".into()));
    }
    Ok(cid)
}

pub async fn read_file(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Query(q): Query<FileQuery>,
) -> AppResult<Json<FileContent>> {
    let row = fetch_owned(&st, &user, id).await?;
    let path = site_path(&q.path)?;
    let cid = static_site_container(&st, &row).await?;
    // base64 keeps binary-safe transport through the exec stream.
    let (out, code) = docker::exec(
        &st.docker,
        &cid,
        &format!("base64 '{path}' | tr -d '\\n'"),
        FILE_TIMEOUT,
    )
    .await?;
    if code != Some(0) {
        return Err(AppError::NotFound);
    }
    let bytes = B64
        .decode(out.trim())
        .map_err(|e| AppError::Internal(format!("decode file: {e}")))?;
    Ok(Json(FileContent {
        path: q.path,
        content: String::from_utf8_lossy(&bytes).into_owned(),
    }))
}

pub async fn write_file(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<FileBody>,
) -> AppResult<StatusCode> {
    if body.content.len() > MAX_FILE_BYTES {
        return Err(AppError::BadRequest("file is larger than 1 MiB".into()));
    }
    let row = fetch_owned(&st, &user, id).await?;
    let path = site_path(&body.path)?;
    let cid = static_site_container(&st, &row).await?;
    let cmd = format!(
        "set -e; mkdir -p \"$(dirname '{path}')\"; echo '{}' | base64 -d > '{path}'; chmod 644 '{path}'",
        B64.encode(body.content.as_bytes())
    );
    let (out, code) = docker::exec(&st.docker, &cid, &cmd, FILE_TIMEOUT).await?;
    if code != Some(0) {
        return Err(AppError::Internal(format!("write failed: {}", out.trim())));
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- setup job

async fn set_status(st: &AppState, id: Uuid, status: &str) -> AppResult<()> {
    sqlx::query("UPDATE websites SET status = $1, error = NULL, failed_step = NULL WHERE id = $2")
        .bind(status)
        .bind(id)
        .execute(&st.db)
        .await?;
    Ok(())
}

pub async fn run_setup(st: AppState, id: Uuid) {
    match setup(&st, id).await {
        Ok(()) => tracing::info!("website {id} is live"),
        Err(e) => {
            tracing::error!("website {id} setup failed: {e}");
            let _ = sqlx::query(
                "UPDATE websites SET failed_step = status, status = 'error', error = $1 WHERE id = $2",
            )
                .bind(e.to_string())
                .bind(id)
                .execute(&st.db)
                .await;
        }
    }
}

#[derive(sqlx::FromRow)]
struct SetupRow {
    stack: String,
    container_id: Option<String>,
    domain_id: Uuid,
}

async fn setup(st: &AppState, id: Uuid) -> AppResult<()> {
    let row: SetupRow = sqlx::query_as(
        "SELECT w.stack, s.container_id, w.domain_id \
         FROM websites w JOIN servers s ON s.id = w.server_id WHERE w.id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?
    .ok_or(AppError::NotFound)?;
    let mut domain: Domain = sqlx::query_as(&format!(
        "SELECT {DOMAIN_COLUMNS} FROM domains WHERE id = $1"
    ))
    .bind(row.domain_id)
    .fetch_one(&st.db)
    .await?;

    // 1. Domain registration.
    if domain.status != "registered" {
        set_status(st, id, "registering_domain").await?;
        domain = domains::complete_registration(st, &domain).await?;
    }

    // 2. The server must be up.
    let cid = row
        .container_id
        .ok_or_else(|| AppError::Conflict("server is not provisioned yet".into()))?;
    let (status, _) = docker::inspect(&st.docker, &cid, &st.vps_network).await?;
    if status != "running" {
        return Err(AppError::Conflict(format!(
            "server must be running (it is {status})"
        )));
    }

    // 3-4. Web server and starter content.
    if row.stack == "static" {
        set_status(st, id, "installing_webserver").await?;
        run_script(
            st,
            &cid,
            &install_nginx_script(),
            INSTALL_TIMEOUT,
            "installing nginx",
        )
        .await?;

        set_status(st, id, "deploying_content").await?;
        let index = B64.encode(starter_page(&domain.name));
        let cmd = format!(
            "set -e; [ -f {WEB_ROOT}/index.html ] || echo '{index}' | base64 -d > {WEB_ROOT}/index.html; \
             chmod 644 {WEB_ROOT}/index.html"
        );
        run_script(st, &cid, &cmd, FILE_TIMEOUT, "deploying content").await?;
    }

    // 5. DNS.
    set_status(st, id, "configuring_dns").await?;
    let note = match domain.provider.as_str() {
        "local" => "Local domain: *.localhost resolves to this machine, no DNS needed.".to_string(),
        "external" => external_dns_note(&domain.name, st.public_ip.as_deref()).await,
        _ => {
            let ip = st.public_ip.as_deref().ok_or_else(|| {
                AppError::Internal("PUBLIC_IP is not configured, cannot create DNS records".into())
            })?;
            st.registrar.point_to(&domain.name, ip).await?;
            format!(
                "A records for {0} and www.{0} point to {ip}. Propagation can take a few minutes.",
                domain.name
            )
        }
    };
    sqlx::query("UPDATE websites SET dns_note = $1 WHERE id = $2")
        .bind(&note)
        .bind(id)
        .execute(&st.db)
        .await?;

    // 6. Reverse proxy (and automatic HTTPS for public domains).
    set_status(st, id, "configuring_proxy").await?;
    st.proxy.apply(&st.db).await?;

    set_status(st, id, "live").await?;
    Ok(())
}

async fn run_script(
    st: &AppState,
    cid: &str,
    script: &str,
    timeout: Duration,
    what: &str,
) -> AppResult<()> {
    let (out, code) = docker::exec(&st.docker, cid, script, timeout).await?;
    if code == Some(0) {
        return Ok(());
    }
    let tail: String = {
        let t = out.trim();
        let start = t.char_indices().rev().nth(600).map(|(i, _)| i).unwrap_or(0);
        t[start..].to_string()
    };
    Err(AppError::Internal(format!(
        "{what} failed (exit {code:?}): {tail}"
    )))
}

async fn external_dns_note(name: &str, public_ip: Option<&str>) -> String {
    let resolved: Vec<String> = match tokio::net::lookup_host((name, 80)).await {
        Ok(addrs) => addrs.map(|a| a.ip().to_string()).collect(),
        Err(_) => Vec::new(),
    };
    let target = public_ip.unwrap_or("this host's public IP");
    match (public_ip, resolved.is_empty()) {
        (Some(ip), false) if resolved.iter().any(|r| r == ip) => {
            format!("DNS OK: {name} resolves to {ip}.")
        }
        (_, true) => format!(
            "{name} does not resolve yet. At your DNS provider, add A records for {name} and www.{name} pointing to {target}."
        ),
        _ => format!(
            "{name} resolves to {} — change its A records (and www) to {target}.",
            resolved.join(", ")
        ),
    }
}

fn install_nginx_script() -> String {
    let conf = B64.encode(NGINX_CONF);
    format!(
        r#"set -e
if command -v nginx >/dev/null 2>&1; then :
elif command -v apk >/dev/null 2>&1; then apk add --no-cache nginx >/dev/null
elif command -v apt-get >/dev/null 2>&1; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq >/dev/null && apt-get install -y -qq nginx >/dev/null
elif command -v dnf >/dev/null 2>&1; then dnf install -y -q nginx >/dev/null
elif command -v yum >/dev/null 2>&1; then yum install -y -q nginx >/dev/null
else echo "no supported package manager found" >&2; exit 1
fi
mkdir -p {WEB_ROOT} /var/log/nginx /run
chmod 755 /var/www {WEB_ROOT}
echo '{conf}' | base64 -d > /etc/nginx/nginx.conf
nginx -t 2>&1
pid=$(cat /run/nginx.pid 2>/dev/null || true)
if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then nginx -s reload; else rm -f /run/nginx.pid; nginx; fi
"#
    )
}

/// Starts nginx again after a server power cycle (the VPS has no init system).
pub async fn on_server_started(st: AppState, server_id: Uuid, cid: String) {
    let has_static: Result<Option<(Uuid,)>, _> = sqlx::query_as(
        "SELECT id FROM websites WHERE server_id = $1 AND stack = 'static' AND status = 'live' LIMIT 1",
    )
    .bind(server_id)
    .fetch_optional(&st.db)
    .await;
    if let Ok(Some(_)) = has_static {
        let cmd = "pid=$(cat /run/nginx.pid 2>/dev/null || true); \
                   if [ -n \"$pid\" ] && kill -0 \"$pid\" 2>/dev/null; then :; \
                   elif command -v nginx >/dev/null; then rm -f /run/nginx.pid; nginx; fi";
        if let Err(e) = docker::exec(&st.docker, &cid, cmd, FILE_TIMEOUT).await {
            tracing::warn!("could not restart nginx on {server_id}: {e}");
        }
    }
}

/// Called at startup: jobs cannot survive a restart, so flag them for retry.
pub async fn recover_interrupted(st: &AppState) -> AppResult<()> {
    let r = sqlx::query(
        "UPDATE websites SET failed_step = status, status = 'error', \
         error = 'setup was interrupted by a backend restart; press Retry' \
         WHERE status NOT IN ('live', 'error')",
    )
    .execute(&st.db)
    .await?;
    if r.rows_affected() > 0 {
        tracing::warn!(
            "{} website setup job(s) were interrupted",
            r.rows_affected()
        );
    }
    Ok(())
}

const NGINX_CONF: &str = r#"worker_processes auto;
pid /run/nginx.pid;
error_log /var/log/nginx/error.log warn;

events { worker_connections 1024; }

http {
    include /etc/nginx/mime.types;
    default_type application/octet-stream;
    sendfile on;
    server_tokens off;
    access_log /var/log/nginx/access.log;

    server {
        listen 80 default_server;
        server_name _;
        root /var/www/site;
        index index.html;
        location / { try_files $uri $uri/ =404; }
    }
}
"#;

fn starter_page(domain: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{domain}</title>
  <style>
    body {{ margin: 0; min-height: 100vh; display: grid; place-items: center;
           font-family: system-ui, sans-serif; background: #0d1117; color: #e6edf3; }}
    main {{ text-align: center; padding: 2rem; }}
    h1 {{ font-size: 2.5rem; margin: 0 0 .5rem; }}
    p {{ color: #8b949e; }}
  </style>
</head>
<body>
  <main>
    <h1>{domain}</h1>
    <p>Your website is live. Edit this page from the meinvps panel.</p>
  </main>
</body>
</html>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::site_path;

    #[test]
    fn site_paths() {
        assert_eq!(site_path("index.html").unwrap(), "/var/www/site/index.html");
        assert_eq!(
            site_path("/css/app.css").unwrap(),
            "/var/www/site/css/app.css"
        );
        for bad in [
            "",
            "../etc/passwd",
            "a/../../b",
            "a//b",
            "a b",
            "x'y",
            "a/./b",
        ] {
            assert!(site_path(bad).is_err(), "{bad:?} should be rejected");
        }
    }
}
