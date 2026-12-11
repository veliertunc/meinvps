use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct User {
    pub id: Uuid,
    pub email: String,
    pub password_hash: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Server {
    pub id: Uuid,
    #[serde(skip_serializing)]
    #[allow(dead_code)]
    pub user_id: Uuid,
    pub name: String,
    pub image: String,
    pub plan: String,
    pub cpus: f64,
    pub memory_mb: i32,
    pub container_id: Option<String>,
    pub status: String,
    pub ip_address: Option<String>,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct Plan {
    pub id: &'static str,
    pub name: &'static str,
    pub cpus: f64,
    pub memory_mb: i32,
}

pub const PLANS: &[Plan] = &[
    Plan {
        id: "nano",
        name: "Nano",
        cpus: 0.25,
        memory_mb: 256,
    },
    Plan {
        id: "small",
        name: "Small",
        cpus: 0.5,
        memory_mb: 512,
    },
    Plan {
        id: "medium",
        name: "Medium",
        cpus: 1.0,
        memory_mb: 1024,
    },
    Plan {
        id: "large",
        name: "Large",
        cpus: 2.0,
        memory_mb: 2048,
    },
];

#[derive(Debug, Serialize)]
pub struct OsImage {
    pub id: &'static str,
    pub name: &'static str,
}

pub const IMAGES: &[OsImage] = &[
    OsImage {
        id: "ubuntu:24.04",
        name: "Ubuntu 24.04 LTS",
    },
    OsImage {
        id: "debian:12",
        name: "Debian 12 (Bookworm)",
    },
    OsImage {
        id: "alpine:3.20",
        name: "Alpine Linux 3.20",
    },
    OsImage {
        id: "rockylinux:9",
        name: "Rocky Linux 9",
    },
];

#[derive(Debug, Deserialize)]
pub struct Credentials {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct AuthResponse {
    pub token: String,
    pub email: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateServer {
    pub name: String,
    pub image: String,
    pub plan: String,
}

#[derive(Debug, Deserialize)]
pub struct ExecRequest {
    pub command: String,
}

#[derive(Debug, Serialize)]
pub struct ExecResponse {
    pub output: String,
    pub exit_code: Option<i64>,
}

#[derive(Debug, Serialize, Default)]
pub struct VpsStats {
    pub cpu_percent: f64,
    pub memory_usage_bytes: u64,
    pub memory_limit_bytes: u64,
    pub network_rx_bytes: u64,
    pub network_tx_bytes: u64,
    pub pids: u64,
}
