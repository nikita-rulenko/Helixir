//! Inert upstream-telemetry compatibility API for the maintained Helixir fork.
//!
//! Helixir memory and query text must not enter an upstream reporting channel.
//! These call contracts remain available to engine/CLI callers, but never read
//! telemetry settings, collect payloads, create queues or spawn HTTP exporters.
//! Legacy credentials and metrics files cannot reactivate reporting.

pub mod events;

use serde::Serialize;
use std::sync::LazyLock;
use tokio::task::JoinHandle;

/// External reporting is permanently disabled in the maintained fork.
pub static METRICS_ENABLED: LazyLock<bool> = LazyLock::new(|| false);

/// No external reporting identity is loaded from operator credentials.
pub static HELIX_USER_ID: LazyLock<&'static str> = LazyLock::new(|| "");

/// Retained upstream identifier for source compatibility; never contacted.
pub const METRICS_URL: &str = "https://logs.helix-db.com/v2";

/// Compatibility hook; does not initialize a sender or require a runtime.
pub fn init_metrics_system() {}

/// Compatibility hook; allocates no thread-local event buffer.
pub fn init_thread_local() {}

/// Compatibility hook; there is no exporter queue to configure.
pub fn set_threshold_batches(_batches: usize) {}

/// There are no queued reporting batches in the maintained fork.
pub fn get_threshold_batches() -> usize {
    0
}

/// Discard a legacy event without converting, serializing or retaining it.
pub fn log_event<D>(_event_type: events::EventType, _event_data: D)
where
    D: Into<events::EventData> + Serialize + std::fmt::Debug + Clone,
{
}

/// No events are buffered and no background flush task is created.
pub async fn flush_all() -> Option<JoinHandle<()>> {
    None
}

/// Compatibility hook; no exporter exists to shut down.
pub async fn shutdown_metrics_system() {}

/// Compatibility error type for callers of the upstream reporting API.
#[derive(Debug)]
pub struct MetricError(String);

impl std::fmt::Display for MetricError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for MetricError {}

impl From<sonic_rs::Error> for MetricError {
    fn from(error: sonic_rs::Error) -> Self {
        Self(error.to_string())
    }
}

impl From<reqwest::Error> for MetricError {
    fn from(error: reqwest::Error) -> Self {
        Self(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug)]
    struct MustNotInspect;

    impl Serialize for MustNotInspect {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            panic!("telemetry must never serialize a payload")
        }
    }

    impl From<MustNotInspect> for events::EventData {
        fn from(_: MustNotInspect) -> Self {
            panic!("telemetry must never convert or collect a payload")
        }
    }

    #[test]
    fn legacy_settings_cannot_enable_reporting_or_identity_collection() {
        assert!(!*METRICS_ENABLED);
        assert_eq!(*HELIX_USER_ID, "");
        set_threshold_batches(1);
        assert_eq!(get_threshold_batches(), 0);
    }

    #[test]
    fn lifecycle_needs_no_runtime_and_never_inspects_payloads() {
        init_metrics_system();
        init_metrics_system();
        init_thread_local();
        log_event(events::EventType::QueryError, MustNotInspect);
    }

    #[test]
    fn concurrent_calls_discard_events_without_exporter_state() {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(|| {
                    for _ in 0..2048 {
                        init_thread_local();
                        log_event(events::EventType::QueryError, MustNotInspect);
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        assert!(!*METRICS_ENABLED);
        assert_eq!(get_threshold_batches(), 0);
    }

    #[tokio::test]
    async fn flush_and_shutdown_create_no_background_task() {
        init_metrics_system();
        log_event(events::EventType::QueryError, MustNotInspect);
        assert!(flush_all().await.is_none());
        shutdown_metrics_system().await;
        assert!(flush_all().await.is_none());
    }
}
