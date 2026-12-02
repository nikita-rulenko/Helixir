//! Upstream reporting is disabled by policy in the maintained Helixir CLI.

use crate::{
    MetricsAction,
    metrics_sender::{MetricsLevel, load_metrics_config, save_metrics_config},
    output,
};
use eyre::Result;

pub async fn run(action: MetricsAction) -> Result<()> {
    match action {
        MetricsAction::Full | MetricsAction::Basic => {
            eyre::bail!(
                "External telemetry is disabled in the maintained Helixir build; legacy settings cannot enable it"
            );
        }
        MetricsAction::Off => {
            let mut config = load_metrics_config().unwrap_or_default();
            config.level = MetricsLevel::Off;
            save_metrics_config(&config)?;
            output::success("External telemetry is disabled");
            Ok(())
        }
        MetricsAction::Status => {
            println!("External telemetry: disabled (maintained Helixir policy)");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn legacy_enable_commands_fail_without_prompt_or_config_write() {
        for action in [MetricsAction::Full, MetricsAction::Basic] {
            let error = run(action).await.unwrap_err();
            assert!(error.to_string().contains("disabled"));
        }
    }

    #[tokio::test]
    async fn status_does_not_require_configuration() {
        run(MetricsAction::Status).await.unwrap();
    }
}
