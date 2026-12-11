use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    auth::{hash_password, issue_token, verify_password, AuthUser},
    docker,
    error::{AppError, AppResult},
    models::*,
    AppState,
};

// ---------------------------------------------------------------- meta

pub async fn health(State(st): State<AppState>) -> Json<Value> {
    let db_ok = sqlx::query("SELECT 1").execute(&st.db).await.is_ok();
    let docker_ok = st.docker.ping().await.is_ok();
    Json(json!({ "status": "ok", "database": db_ok, "docker": docker_ok }))
}

pub async fn list_plans() -> Json<&'static [Plan]> {
    Json(PLANS)
}

pub async fn list_images() -> Json<&'static [OsImage]> {
    Json(IMAGES)
}

// ---------------------------------------------------------------- auth

fn validate_credentials(c: &Credentials) -> AppResult<String> {
    let email = c.email.trim().to_lowercase();
    if !email.contains('@') || email.len() < 3 || email.len() > 254 {
        return Err(AppError::BadRequest("invalid email address".into()));
    }
    if c.password.len() < 8 || c.password.len() > 128 {
        return Err(AppError::BadRequest(
            "password must be 8-128 characters".into(),
        ));
    }
    Ok(email)
}

pub async fn register(
    State(st): State<AppState>,
    Json(req): Json<Credentials>,
) -> AppResult<(StatusCode, Json<AuthResponse>)> {
    let email = validate_credentials(&req)?;
    let hash = hash_password(&req.password)?;
    let id = Uuid::new_v4();

    let res = sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(&email)
        .bind(&hash)
        .execute(&st.db)
        .await;
    if let Err(sqlx::Error::Database(db)) = &res {
        if db.code().as_deref() == Some("23505") {
            return Err(AppError::Conflict("email already registered".into()));
        }
    }
    res?;

    let token = issue_token(&st.jwt_secret, id, &email)?;
    Ok((StatusCode::CREATED, Json(AuthResponse { token, email })))
}

pub async fn login(
    State(st): State<AppState>,
    Json(req): Json<Credentials>,
) -> AppResult<Json<AuthResponse>> {
    let email = req.email.trim().to_lowercase();
    let user: Option<User> =
        sqlx::query_as("SELECT id, email, password_hash FROM users WHERE email = $1")
            .bind(&email)
            .fetch_optional(&st.db)
            .await?;

    let user = user
        .filter(|u| verify_password(&req.password, &u.password_hash))
        .ok_or(AppError::Unauthorized)?;

    let token = issue_token(&st.jwt_secret, user.id, &user.email)?;
    Ok(Json(AuthResponse {
        token,
        email: user.email,
    }))
}

pub async fn me(user: AuthUser) -> Json<Value> {
    Json(json!({ "id": user.id, "email": user.email }))
}

// ---------------------------------------------------------------- servers

const SERVER_COLUMNS: &str = "id, user_id, name, image, plan, cpus, memory_mb, container_id, \
                              status, ip_address, error, created_at";

async fn fetch_owned(st: &AppState, user: &AuthUser, id: Uuid) -> AppResult<Server> {
    sqlx::query_as::<_, Server>(&format!(
        "SELECT {SERVER_COLUMNS} FROM servers WHERE id = $1 AND user_id = $2"
    ))
    .bind(id)
    .bind(user.id)
    .fetch_optional(&st.db)
    .await?
    .ok_or(AppError::NotFound)
}

/// Sync the stored status/IP with what Docker reports.
async fn refresh(st: &AppState, server: &mut Server) -> AppResult<()> {
    let Some(cid) = server.container_id.clone() else {
        return Ok(());
    };
    let (status, ip) = docker::inspect(&st.docker, &cid, &st.vps_network).await?;
    if status != server.status || ip != server.ip_address {
        sqlx::query("UPDATE servers SET status = $1, ip_address = $2 WHERE id = $3")
            .bind(&status)
            .bind(&ip)
            .bind(server.id)
            .execute(&st.db)
            .await?;
        server.status = status;
        server.ip_address = ip;
    }
    Ok(())
}

fn validate_hostname(name: &str) -> AppResult<()> {
    let ok = !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-');
    if ok {
        Ok(())
    } else {
        Err(AppError::BadRequest(
            "name must be 1-32 chars of lowercase letters, digits and '-' (not at the ends)".into(),
        ))
    }
}

pub async fn list_servers(
    State(st): State<AppState>,
    user: AuthUser,
) -> AppResult<Json<Vec<Server>>> {
    let mut servers = sqlx::query_as::<_, Server>(&format!(
        "SELECT {SERVER_COLUMNS} FROM servers WHERE user_id = $1 ORDER BY created_at DESC"
    ))
    .bind(user.id)
    .fetch_all(&st.db)
    .await?;

    for s in servers.iter_mut() {
        if let Err(e) = refresh(&st, s).await {
            tracing::warn!("refresh {} failed: {e}", s.id);
        }
    }
    Ok(Json(servers))
}

pub async fn create_server(
    State(st): State<AppState>,
    user: AuthUser,
    Json(req): Json<CreateServer>,
) -> AppResult<(StatusCode, Json<Server>)> {
    let name = req.name.trim().to_lowercase();
    validate_hostname(&name)?;
    let plan = PLANS
        .iter()
        .find(|p| p.id == req.plan)
        .ok_or_else(|| AppError::BadRequest("unknown plan".into()))?;
    if !IMAGES.iter().any(|i| i.id == req.image) {
        return Err(AppError::BadRequest("unsupported image".into()));
    }

    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM servers WHERE user_id = $1")
        .bind(user.id)
        .fetch_one(&st.db)
        .await?;
    if count.0 >= st.max_servers_per_user {
        return Err(AppError::BadRequest(format!(
            "server limit reached ({} per account)",
            st.max_servers_per_user
        )));
    }

    let res = sqlx::query_as::<_, Server>(&format!(
        "INSERT INTO servers (id, user_id, name, image, plan, cpus, memory_mb, status) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'provisioning') RETURNING {SERVER_COLUMNS}"
    ))
    .bind(Uuid::new_v4())
    .bind(user.id)
    .bind(&name)
    .bind(&req.image)
    .bind(plan.id)
    .bind(plan.cpus)
    .bind(plan.memory_mb)
    .fetch_one(&st.db)
    .await;

    let server = match res {
        Ok(s) => s,
        Err(sqlx::Error::Database(db)) if db.code().as_deref() == Some("23505") => {
            return Err(AppError::Conflict(
                "you already have a server with that name".into(),
            ));
        }
        Err(e) => return Err(e.into()),
    };

    tokio::spawn(provision(st.clone(), server.clone()));
    Ok((StatusCode::ACCEPTED, Json(server)))
}

/// Pull the image, create and start the container, then record the result.
async fn provision(st: AppState, server: Server) {
    let result: AppResult<()> = async {
        docker::pull_image(&st.docker, &server.image).await?;
        let cid = docker::create_vps(
            &st.docker,
            &st.vps_network,
            server.id,
            &server.name,
            &server.image,
            server.cpus,
            server.memory_mb,
        )
        .await?;

        // The row may have been deleted while we were pulling the image.
        let updated = sqlx::query("UPDATE servers SET container_id = $1 WHERE id = $2")
            .bind(&cid)
            .bind(server.id)
            .execute(&st.db)
            .await?;
        if updated.rows_affected() == 0 {
            docker::remove(&st.docker, &cid).await?;
            return Ok(());
        }

        docker::start(&st.docker, &cid).await?;
        let (status, ip) = docker::inspect(&st.docker, &cid, &st.vps_network).await?;
        sqlx::query("UPDATE servers SET status = $1, ip_address = $2, error = NULL WHERE id = $3")
            .bind(status)
            .bind(ip)
            .bind(server.id)
            .execute(&st.db)
            .await?;
        Ok(())
    }
    .await;

    if let Err(e) = result {
        tracing::error!("provisioning {} failed: {e}", server.id);
        let _ = sqlx::query("UPDATE servers SET status = 'error', error = $1 WHERE id = $2")
            .bind(e.to_string())
            .bind(server.id)
            .execute(&st.db)
            .await;
    } else {
        tracing::info!("provisioned server {} ({})", server.name, server.id);
    }
}

pub async fn get_server(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Server>> {
    let mut server = fetch_owned(&st, &user, id).await?;
    refresh(&st, &mut server).await?;
    Ok(Json(server))
}

#[derive(Clone, Copy)]
enum Power {
    Start,
    Stop,
    Restart,
}

async fn power(st: AppState, user: AuthUser, id: Uuid, action: Power) -> AppResult<Json<Server>> {
    let mut server = fetch_owned(&st, &user, id).await?;
    let cid = server
        .container_id
        .clone()
        .ok_or_else(|| AppError::Conflict("server is not provisioned yet".into()))?;
    match action {
        Power::Start => docker::start(&st.docker, &cid).await?,
        Power::Stop => docker::stop(&st.docker, &cid).await?,
        Power::Restart => docker::restart(&st.docker, &cid).await?,
    }
    if matches!(action, Power::Start | Power::Restart) {
        // The VPS has no init system: bring its web server back up.
        tokio::spawn(crate::websites::on_server_started(
            st.clone(),
            server.id,
            cid.clone(),
        ));
    }
    refresh(&st, &mut server).await?;
    Ok(Json(server))
}

pub async fn start_server(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Server>> {
    power(st, user, id, Power::Start).await
}

pub async fn stop_server(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Server>> {
    power(st, user, id, Power::Stop).await
}

pub async fn restart_server(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Server>> {
    power(st, user, id, Power::Restart).await
}

pub async fn delete_server(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let server = fetch_owned(&st, &user, id).await?;
    if let Some(cid) = &server.container_id {
        docker::remove(&st.docker, cid).await?;
    }
    sqlx::query("DELETE FROM servers WHERE id = $1")
        .bind(id)
        .execute(&st.db)
        .await?;
    // Its websites were removed by the cascade; drop their proxy routes.
    st.proxy.apply(&st.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn server_stats(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<VpsStats>> {
    let mut server = fetch_owned(&st, &user, id).await?;
    refresh(&st, &mut server).await?;
    match (&server.container_id, server.status.as_str()) {
        (Some(cid), "running") => Ok(Json(docker::stats(&st.docker, cid).await?)),
        _ => Ok(Json(VpsStats::default())),
    }
}

pub async fn server_exec(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(req): Json<ExecRequest>,
) -> AppResult<Json<ExecResponse>> {
    if req.command.trim().is_empty() || req.command.len() > 4096 {
        return Err(AppError::BadRequest(
            "command must be 1-4096 characters".into(),
        ));
    }
    let mut server = fetch_owned(&st, &user, id).await?;
    refresh(&st, &mut server).await?;
    let cid = match (&server.container_id, server.status.as_str()) {
        (Some(cid), "running") => cid.clone(),
        _ => return Err(AppError::Conflict("server must be running".into())),
    };
    let (output, exit_code) = docker::exec(
        &st.docker,
        &cid,
        &req.command,
        std::time::Duration::from_secs(30),
    )
    .await?;
    Ok(Json(ExecResponse { output, exit_code }))
}
