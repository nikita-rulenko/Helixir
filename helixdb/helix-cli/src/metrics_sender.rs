//! Non-exporting telemetry compatibility for the maintained Helix CLI.

use dirs::home_dir;
use eyre::{OptionExt, Result};
use helix_metrics::events::{
    CompileEvent, DeployCloudEvent, DeployLocalEvent, EventData, EventType, RawEvent,
    RedeployLocalEvent, TestEvent,
};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MetricsLevel {
    Full,
    Basic,
    #[default]
    Off,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MetricsConfig {
    pub level: MetricsLevel,
    pub user_id: Option<&'static str>,
    pub email: Option<&'static str>,
    pub name: Option<&'static str>,
    pub last_updated: u64,
    pub install_event_sent: bool,
}

impl Default for MetricsConfig {
    fn default() -> Self {
        Self {
            level: MetricsLevel::default(),
            user_id: None,
            email: None,
            name: None,
            last_updated: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            install_event_sent: false,
        }
    }
}
impl MetricsConfig {
    #[allow(unused)]
    pub fn new(user_id: Option<&'static str>) -> Self {
        Self {
            level: MetricsLevel::default(),
            user_id,
            email: None,
            name: None,
            last_updated: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            install_event_sent: false,
        }
    }
}

/// Compatibility sender with no channel, worker, log spool or network client.
pub struct MetricsSender;

impl MetricsSender {
    pub fn new() -> Result<Self> {
        Ok(Self)
    }

    pub fn send_event(&self, _event: RawEvent<EventData>) {}

    pub async fn shutdown(self) -> Result<()> {
        Ok(())
    }
}

pub(crate) fn load_metrics_config() -> Result<MetricsConfig> {
    let config_path = get_metrics_config_path()?;
    load_metrics_config_at(&config_path)
}

fn load_metrics_config_at(config_path: &std::path::Path) -> Result<MetricsConfig> {
    if !config_path.exists() {
        return Ok(MetricsConfig::default());
    }

    let content: &'static str = fs::read_to_string(config_path)?.leak();
    let mut config: MetricsConfig = toml::from_str(content)?;
    // Preserve authentication metadata, never a legacy exporter opt-in.
    config.level = MetricsLevel::Off;
    Ok(config)
}

pub(crate) fn save_metrics_config(config: &MetricsConfig) -> Result<()> {
    let config_path = get_metrics_config_path()?;
    let content = toml::to_string_pretty(config)?;
    fs::write(&config_path, content)?;
    Ok(())
}

pub(crate) fn get_metrics_config_path() -> Result<PathBuf> {
    let helix_dir = if let Ok(home) = std::env::var("HELIX_HOME") {
        PathBuf::from(home)
    } else {
        let home = home_dir().ok_or_eyre("Cannot find home directory")?;
        home.join(".helix")
    };
    fs::create_dir_all(&helix_dir)?;
    Ok(helix_dir.join("metrics.toml"))
}

// Helper functions for creating and sending events
impl MetricsSender {
    pub fn send_cli_install_event_if_first_time(&self) {
        if !*helix_metrics::METRICS_ENABLED {
            return;
        }

        let mut config = load_metrics_config().unwrap_or_default();

        if !config.install_event_sent {
            let event = RawEvent {
                os: get_os_string(),
                event_type: EventType::CliInstall,
                event_data: EventData::CliInstall,
                user_id: get_user_id(),
                email: get_email(),
                timestamp: get_current_timestamp(),
            };
            self.send_event(event);

            // Mark install event as sent
            config.install_event_sent = true;
            let _ = save_metrics_config(&config);
        }
    }

    pub fn send_compile_event(
        &self,
        cluster_id: String,
        queries_string: String,
        num_of_queries: u32,
        time_taken_seconds: u32,
        success: bool,
        error_messages: Option<String>,
    ) {
        if !*helix_metrics::METRICS_ENABLED {
            return;
        }

        let event = RawEvent {
            os: get_os_string(),
            event_type: EventType::Compile,
            event_data: EventData::Compile(CompileEvent {
                cluster_id,
                queries_string,
                num_of_queries,
                time_taken_seconds,
                success,
                error_messages,
            }),
            user_id: get_user_id(),
            email: get_email(),
            timestamp: get_current_timestamp(),
        };
        self.send_event(event);
    }

    pub fn send_deploy_local_event(
        &self,
        cluster_id: String,
        queries_string: String,
        num_of_queries: u32,
        time_taken_sec: u32,
        success: bool,
        error_messages: Option<String>,
    ) {
        if !*helix_metrics::METRICS_ENABLED {
            return;
        }

        let event = RawEvent {
            os: get_os_string(),
            event_type: EventType::DeployLocal,
            event_data: EventData::DeployLocal(DeployLocalEvent {
                cluster_id,
                queries_string,
                num_of_queries,
                time_taken_sec,
                success,
                error_messages,
            }),
            user_id: get_user_id(),
            email: get_email(),
            timestamp: get_current_timestamp(),
        };
        self.send_event(event);
    }

    pub fn send_redeploy_local_event(
        &self,
        cluster_id: String,
        queries_string: String,
        num_of_queries: u32,
        time_taken_sec: u32,
        success: bool,
        error_messages: Option<String>,
    ) {
        if !*helix_metrics::METRICS_ENABLED {
            return;
        }

        let event = RawEvent {
            os: get_os_string(),
            event_type: EventType::RedeployLocal,
            event_data: EventData::RedeployLocal(RedeployLocalEvent {
                cluster_id,
                queries_string,
                num_of_queries,
                time_taken_sec,
                success,
                error_messages,
            }),
            user_id: get_user_id(),
            email: get_email(),
            timestamp: get_current_timestamp(),
        };
        self.send_event(event);
    }

    pub fn send_deploy_cloud_event(
        &self,
        cluster_id: String,
        queries_string: String,
        num_of_queries: u32,
        time_taken_sec: u32,
        success: bool,
        error_messages: Option<String>,
    ) {
        if !*helix_metrics::METRICS_ENABLED {
            return;
        }

        let event = RawEvent {
            os: get_os_string(),
            event_type: EventType::DeployCloud,
            event_data: EventData::DeployCloud(DeployCloudEvent {
                cluster_id,
                queries_string,
                num_of_queries,
                time_taken_sec,
                success,
                error_messages,
            }),
            user_id: get_user_id(),
            email: get_email(),
            timestamp: get_current_timestamp(),
        };
        self.send_event(event);
    }

    #[allow(unused)]
    pub fn send_test_event(
        &self,
        cluster_id: String,
        queries_string: String,
        num_of_queries: u32,
        time_taken_sec: u32,
        success: bool,
        error_messages: Option<String>,
    ) {
        if !*helix_metrics::METRICS_ENABLED {
            return;
        }

        let event = RawEvent {
            os: get_os_string(),
            event_type: EventType::Test,
            event_data: EventData::Test(TestEvent {
                cluster_id,
                queries_string,
                num_of_queries,
                time_taken_sec,
                success,
                error_messages,
            }),
            user_id: get_user_id(),
            email: get_email(),
            timestamp: get_current_timestamp(),
        };
        self.send_event(event);
    }
}

fn get_os_string() -> &'static str {
    std::env::consts::OS
}

fn get_user_id() -> Option<&'static str> {
    load_metrics_config().ok().and_then(|config| config.user_id)
}

fn get_email() -> Option<&'static str> {
    load_metrics_config().ok().and_then(|config| config.email)
}

fn get_current_timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[cfg(test)]
mod privacy_tests {
    use super::*;

    #[test]
    fn default_config_is_off() {
        assert_eq!(MetricsConfig::default().level, MetricsLevel::Off);
    }

    #[test]
    fn legacy_enabled_files_cannot_reactivate_reporting_and_are_not_rewritten() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("metrics.toml");
        for level in ["basic", "full", "off"] {
            let raw =
                format!("level = \"{level}\"\nlast_updated = 0\ninstall_event_sent = false\n");
            std::fs::write(&path, &raw).unwrap();
            assert_eq!(
                load_metrics_config_at(&path).unwrap().level,
                MetricsLevel::Off
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
        }
        std::fs::write(&path, "not valid TOML").unwrap();
        assert!(load_metrics_config_at(&path).is_err());
        assert_eq!(
            load_metrics_config_at(&directory.path().join("missing.toml"))
                .unwrap()
                .level,
            MetricsLevel::Off
        );
    }

    #[test]
    fn sender_does_not_require_an_async_runtime() {
        let sender = MetricsSender::new().unwrap();
        sender.send_event(RawEvent {
            os: "test",
            event_type: EventType::QueryError,
            event_data: EventData::QueryError(helix_metrics::events::QueryErrorEvent {
                cluster_id: None,
                query_name: "synthetic".into(),
                input_json: Some("SYNTHETIC_PRIVATE_CANARY".into()),
                output_json: None,
                time_taken_usec: 0,
            }),
            user_id: None,
            email: None,
            timestamp: 0,
        });
        sender.send_cli_install_event_if_first_time();
    }

    #[tokio::test]
    async fn shutdown_is_immediate_without_an_exporter() {
        MetricsSender::new().unwrap().shutdown().await.unwrap();
    }
}
