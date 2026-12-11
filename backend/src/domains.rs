use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    registrar::{normalize_domain, Availability, RegistrarInfo},
    AppState,
};

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Domain {
    pub id: Uuid,
    #[serde(skip_serializing)]
    #[allow(dead_code)]
    pub user_id: Uuid,
    pub name: String,
    pub provider: String,
    pub status: String,
    pub years: i32,
    pub registered_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub const DOMAIN_COLUMNS: &str =
    "id, user_id, name, provider, status, years, registered_at, expires_at, error, created_at";

#[derive(Deserialize)]
pub struct CheckQuery {
    pub name: String,
}

#[derive(Deserialize)]
pub struct RegisterDomain {
    pub name: String,
    #[serde(default = "one")]
    pub years: i32,
    #[serde(default)]
    pub accept_charge: bool,
}

#[derive(Deserialize)]
pub struct ExternalDomain {
    pub name: String,
}

fn one() -> i32 {
    1
}

pub async fn registrar_info(State(st): State<AppState>, _user: AuthUser) -> Json<RegistrarInfo> {
    Json(st.registrar.info(st.public_ip.as_deref()))
}

/// Availability as seen by both this panel (names already claimed here) and the registrar.
pub async fn availability(st: &AppState, name: &str) -> AppResult<Availability> {
    let taken: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM domains WHERE name = $1")
        .bind(name)
        .fetch_optional(&st.db)
        .await?;
    if taken.is_some() {
        return Ok(Availability {
            name: name.to_owned(),
            available: false,
            premium: false,
            price: None,
            currency: None,
            reason: Some("already in use on this panel".into()),
        });
    }
    st.registrar.check(name).await
}

pub async fn check_domain(
    State(st): State<AppState>,
    _user: AuthUser,
    Query(q): Query<CheckQuery>,
) -> AppResult<Json<Availability>> {
    let name = normalize_domain(&q.name)?;
    Ok(Json(availability(&st, &name).await?))
}

pub async fn list_domains(
    State(st): State<AppState>,
    user: AuthUser,
) -> AppResult<Json<Vec<Domain>>> {
    let rows = sqlx::query_as::<_, Domain>(&format!(
        "SELECT {DOMAIN_COLUMNS} FROM domains WHERE user_id = $1 ORDER BY created_at DESC"
    ))
    .bind(user.id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

/// Validates a purchase request and claims the name with a `pending` row.
pub async fn reserve_for_registration(
    st: &AppState,
    user: &AuthUser,
    raw_name: &str,
    years: i32,
    accept_charge: bool,
) -> AppResult<Domain> {
    let name = normalize_domain(raw_name)?;
    if !(1..=10).contains(&years) {
        return Err(AppError::BadRequest(
            "years must be between 1 and 10".into(),
        ));
    }
    let avail = availability(st, &name).await?;
    if !avail.available {
        return Err(AppError::Conflict(format!(
            "{name} is not available: {}",
            avail.reason.unwrap_or_else(|| "taken".into())
        )));
    }
    if st.registrar.info(None).charges && !accept_charge {
        let price = avail
            .price
            .map(|p| format!(" ({p:.2} {}/year)", avail.currency.unwrap_or_default()))
            .unwrap_or_default();
        return Err(AppError::BadRequest(format!(
            "registering {name} charges the registrar account{price}; confirm the charge to continue"
        )));
    }
    insert_domain(st, user, &name, st.registrar.provider(), "pending", years).await
}

async fn insert_domain(
    st: &AppState,
    user: &AuthUser,
    name: &str,
    provider: &str,
    status: &str,
    years: i32,
) -> AppResult<Domain> {
    let res = sqlx::query_as::<_, Domain>(&format!(
        "INSERT INTO domains (id, user_id, name, provider, status, years) \
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING {DOMAIN_COLUMNS}"
    ))
    .bind(Uuid::new_v4())
    .bind(user.id)
    .bind(name)
    .bind(provider)
    .bind(status)
    .bind(years)
    .fetch_one(&st.db)
    .await;
    match res {
        Ok(d) => Ok(d),
        Err(sqlx::Error::Database(db)) if db.code().as_deref() == Some("23505") => Err(
            AppError::Conflict(format!("{name} is already in use on this panel")),
        ),
        Err(e) => Err(e.into()),
    }
}

/// Registers a pending domain with the registrar and records the outcome.
pub async fn complete_registration(st: &AppState, domain: &Domain) -> AppResult<Domain> {
    match st.registrar.register(&domain.name, domain.years).await {
        Ok(reg) => Ok(sqlx::query_as::<_, Domain>(&format!(
            "UPDATE domains SET status = 'registered', registered_at = now(), expires_at = $1, \
             error = NULL WHERE id = $2 RETURNING {DOMAIN_COLUMNS}"
        ))
        .bind(reg.expires_at)
        .bind(domain.id)
        .fetch_one(&st.db)
        .await?),
        Err(e) => {
            sqlx::query("UPDATE domains SET status = 'failed', error = $1 WHERE id = $2")
                .bind(e.to_string())
                .bind(domain.id)
                .execute(&st.db)
                .await?;
            Err(e)
        }
    }
}

pub async fn register_domain(
    State(st): State<AppState>,
    user: AuthUser,
    Json(req): Json<RegisterDomain>,
) -> AppResult<(StatusCode, Json<Domain>)> {
    let pending =
        reserve_for_registration(&st, &user, &req.name, req.years, req.accept_charge).await?;
    let domain = complete_registration(&st, &pending).await?;
    tracing::info!("registered domain {} via {}", domain.name, domain.provider);
    Ok((StatusCode::CREATED, Json(domain)))
}

pub async fn add_external_domain(
    State(st): State<AppState>,
    user: AuthUser,
    Json(req): Json<ExternalDomain>,
) -> AppResult<(StatusCode, Json<Domain>)> {
    let name = normalize_domain(&req.name)?;
    let domain = insert_domain(&st, &user, &name, "external", "registered", 1).await?;
    Ok((StatusCode::CREATED, Json(domain)))
}

pub async fn delete_domain(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let res = sqlx::query("DELETE FROM domains WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user.id)
        .execute(&st.db)
        .await;
    match res {
        Ok(r) if r.rows_affected() == 0 => Err(AppError::NotFound),
        Ok(_) => Ok(StatusCode::NO_CONTENT),
        Err(sqlx::Error::Database(db)) if db.code().as_deref() == Some("23503") => Err(
            AppError::Conflict("a website uses this domain; delete the website first".into()),
        ),
        Err(e) => Err(e.into()),
    }
}
