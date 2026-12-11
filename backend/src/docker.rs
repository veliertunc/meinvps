//! Thin layer over the Docker Engine API. Every "VPS" is a long-running,
//! resource-limited container attached to a dedicated bridge network.

use std::{collections::HashMap, time::Duration};

use bollard::{
    container::{
        Config, CreateContainerOptions, InspectContainerOptions, LogOutput, RemoveContainerOptions,
        RestartContainerOptions, StartContainerOptions, StatsOptions, StopContainerOptions,
    },
    exec::{CreateExecOptions, StartExecResults},
    image::CreateImageOptions,
    models::HostConfig,
    network::{CreateNetworkOptions, InspectNetworkOptions},
    Docker,
};
use futures_util::{StreamExt, TryStreamExt};
use uuid::Uuid;

use crate::{
    error::{is_docker_not_found, AppError, AppResult},
    models::VpsStats,
};

pub const LABEL_MANAGED: &str = "meinvps.managed";
pub const LABEL_SERVER_ID: &str = "meinvps.server_id";

pub async fn ensure_network(docker: &Docker, name: &str) -> AppResult<()> {
    match docker
        .inspect_network(name, None::<InspectNetworkOptions<String>>)
        .await
    {
        Ok(_) => Ok(()),
        Err(e) if is_docker_not_found(&e) => {
            tracing::info!("creating docker network {name}");
            docker
                .create_network(CreateNetworkOptions {
                    name: name.to_string(),
                    driver: "bridge".to_string(),
                    labels: HashMap::from([(LABEL_MANAGED.to_string(), "true".to_string())]),
                    ..Default::default()
                })
                .await?;
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

pub async fn pull_image(docker: &Docker, image: &str) -> AppResult<()> {
    let mut stream = docker.create_image(
        Some(CreateImageOptions {
            from_image: image.to_string(),
            ..Default::default()
        }),
        None,
        None,
    );
    while let Some(progress) = stream.try_next().await? {
        if let Some(err) = progress.error {
            return Err(AppError::Internal(format!("image pull failed: {err}")));
        }
    }
    Ok(())
}

/// Deterministic container name; also its DNS name on the VPS network.
pub fn container_name(server_id: Uuid) -> String {
    format!("meinvps-{}", &server_id.simple().to_string()[..12])
}

pub async fn create_vps(
    docker: &Docker,
    network: &str,
    server_id: Uuid,
    hostname: &str,
    image: &str,
    cpus: f64,
    memory_mb: i32,
) -> AppResult<String> {
    let container_name = container_name(server_id);
    let memory_bytes = i64::from(memory_mb) * 1024 * 1024;

    let config = Config {
        image: Some(image.to_string()),
        hostname: Some(hostname.to_string()),
        // Keep the "machine" alive; users interact through exec.
        cmd: Some(vec![
            "tail".to_string(),
            "-f".to_string(),
            "/dev/null".to_string(),
        ]),
        tty: Some(true),
        labels: Some(HashMap::from([
            (LABEL_MANAGED.to_string(), "true".to_string()),
            (LABEL_SERVER_ID.to_string(), server_id.to_string()),
        ])),
        host_config: Some(HostConfig {
            nano_cpus: Some((cpus * 1_000_000_000.0) as i64),
            memory: Some(memory_bytes),
            memory_swap: Some(memory_bytes),
            pids_limit: Some(512),
            network_mode: Some(network.to_string()),
            init: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    };

    let created = docker
        .create_container(
            Some(CreateContainerOptions {
                name: container_name,
                platform: None,
            }),
            config,
        )
        .await?;
    Ok(created.id)
}

pub async fn start(docker: &Docker, id: &str) -> AppResult<()> {
    docker
        .start_container(id, None::<StartContainerOptions<String>>)
        .await?;
    Ok(())
}

pub async fn stop(docker: &Docker, id: &str) -> AppResult<()> {
    docker
        .stop_container(id, Some(StopContainerOptions { t: 5 }))
        .await?;
    Ok(())
}

pub async fn restart(docker: &Docker, id: &str) -> AppResult<()> {
    docker
        .restart_container(id, Some(RestartContainerOptions { t: 5 }))
        .await?;
    Ok(())
}

/// Force-remove a container; a container that is already gone is not an error.
pub async fn remove(docker: &Docker, id: &str) -> AppResult<()> {
    match docker
        .remove_container(
            id,
            Some(RemoveContainerOptions {
                force: true,
                v: true,
                ..Default::default()
            }),
        )
        .await
    {
        Ok(()) => Ok(()),
        Err(e) if is_docker_not_found(&e) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Returns `(status, ip)` for a container, or `("missing", None)` if it was removed out of band.
pub async fn inspect(
    docker: &Docker,
    id: &str,
    network: &str,
) -> AppResult<(String, Option<String>)> {
    let info = match docker
        .inspect_container(id, None::<InspectContainerOptions>)
        .await
    {
        Ok(info) => info,
        Err(e) if is_docker_not_found(&e) => return Ok(("missing".to_string(), None)),
        Err(e) => return Err(e.into()),
    };

    let status = info
        .state
        .as_ref()
        .and_then(|s| s.status)
        .map(|s| s.to_string())
        .unwrap_or_else(|| "unknown".to_string());

    let ip = info
        .network_settings
        .and_then(|ns| ns.networks)
        .and_then(|nets| nets.get(network).cloned())
        .and_then(|ep| ep.ip_address)
        .filter(|ip| !ip.is_empty());

    Ok((status, ip))
}

pub async fn stats(docker: &Docker, id: &str) -> AppResult<VpsStats> {
    let mut stream = docker.stats(
        id,
        Some(StatsOptions {
            stream: false,
            one_shot: false,
        }),
    );
    let Some(s) = stream.try_next().await? else {
        return Ok(VpsStats::default());
    };

    let cpu_delta =
        s.cpu_stats.cpu_usage.total_usage as f64 - s.precpu_stats.cpu_usage.total_usage as f64;
    let sys_delta = s.cpu_stats.system_cpu_usage.unwrap_or(0) as f64
        - s.precpu_stats.system_cpu_usage.unwrap_or(0) as f64;
    let online = s.cpu_stats.online_cpus.unwrap_or(1).max(1) as f64;
    let cpu_percent = if sys_delta > 0.0 && cpu_delta > 0.0 {
        (cpu_delta / sys_delta) * online * 100.0
    } else {
        0.0
    };

    let (rx, tx) = s
        .networks
        .as_ref()
        .map(|nets| {
            nets.values().fold((0u64, 0u64), |(rx, tx), n| {
                (rx + n.rx_bytes, tx + n.tx_bytes)
            })
        })
        .unwrap_or((0, 0));

    Ok(VpsStats {
        cpu_percent: (cpu_percent * 100.0).round() / 100.0,
        memory_usage_bytes: s.memory_stats.usage.unwrap_or(0),
        memory_limit_bytes: s.memory_stats.limit.unwrap_or(0),
        network_rx_bytes: rx,
        network_tx_bytes: tx,
        pids: s.pids_stats.current.unwrap_or(0),
    })
}

/// Run `sh -c <command>` inside the container and collect combined output.
/// The output is cut off when `timeout` elapses.
pub async fn exec(
    docker: &Docker,
    id: &str,
    command: &str,
    timeout: Duration,
) -> AppResult<(String, Option<i64>)> {
    let created = docker
        .create_exec(
            id,
            CreateExecOptions {
                cmd: Some(vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    command.to_string(),
                ]),
                attach_stdout: Some(true),
                attach_stderr: Some(true),
                tty: Some(false),
                ..Default::default()
            },
        )
        .await?;

    let mut output = String::new();
    if let StartExecResults::Attached {
        output: mut stream, ..
    } = docker.start_exec(&created.id, None).await?
    {
        let collect = async {
            while let Some(chunk) = stream.next().await {
                match chunk? {
                    LogOutput::StdOut { message }
                    | LogOutput::StdErr { message }
                    | LogOutput::Console { message } => {
                        output.push_str(&String::from_utf8_lossy(&message));
                    }
                    LogOutput::StdIn { .. } => {}
                }
                if output.len() > 256 * 1024 {
                    output.push_str("\n[output truncated]");
                    break;
                }
            }
            Ok::<_, bollard::errors::Error>(())
        };
        match tokio::time::timeout(timeout, collect).await {
            Ok(res) => res?,
            Err(_) => output.push_str(&format!(
                "\n[command timed out after {}s]",
                timeout.as_secs()
            )),
        }
    }

    let exit_code = docker
        .inspect_exec(&created.id)
        .await
        .ok()
        .and_then(|i| i.exit_code);
    Ok((output, exit_code))
}
