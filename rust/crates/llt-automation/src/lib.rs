pub mod ipc_server;
pub mod processor;
pub mod schema;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AutomationError {
    #[error("{0}")]
    PipelineNotFound(String),
    #[error("step execution failed ({step}): {message}")]
    StepFailed { step: String, message: String },
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("Pluto script error: {0}")]
    Pluto(#[from] llt_pluto::PlutoError),
    #[error("hardware error: {0}")]
    Hw(#[from] llt_hw::HwError),
    #[error("RGB error: {0}")]
    Rgb(#[from] llt_rgb::RgbError),
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use llt_core::messaging::NotificationOverrides;
    use llt_core::settings::types::{PowerModeState, RGBKeyboardBacklightPreset, ToggleState};
    use uuid::Uuid;

    use crate::processor::{AutomationBackend, AutomationEvent, AutomationProcessor};
    use crate::schema::{
        AutomationPipeline, AutomationStep, AutomationTrigger, DeactivateGpuStepState,
        TypedAutomationStore, parse_automation_json,
    };

    #[derive(Default)]
    struct MockBackend {
        features: Mutex<HashMap<String, String>>,
        notifications: Mutex<Vec<String>>,
        monitors_turned_off: Mutex<usize>,
    }

    impl AutomationBackend for MockBackend {
        fn get_feature(&self, name: &str) -> Result<String, String> {
            let guard = self.features.lock().unwrap_or_else(|p| p.into_inner());
            guard
                .get(name)
                .cloned()
                .ok_or_else(|| format!("missing {name}"))
        }

        fn set_feature(&self, name: &str, value: &str) -> Result<(), String> {
            let mut guard = self.features.lock().unwrap_or_else(|p| p.into_inner());
            guard.insert(name.to_string(), value.to_string());
            Ok(())
        }

        fn set_speaker_volume(&self, _: i32) -> Result<(), String> {
            Ok(())
        }
        fn set_display_brightness(&self, _: i32) -> Result<(), String> {
            Ok(())
        }
        fn set_dpi_scale(&self, _: i32) -> Result<(), String> {
            Ok(())
        }
        fn set_acm(&self, _: bool) -> Result<(), String> {
            Ok(())
        }
        fn set_wifi(&self, _: ToggleState) -> Result<(), String> {
            Ok(())
        }
        fn set_macro_enabled(&self, _: ToggleState) -> Result<(), String> {
            Ok(())
        }
        fn set_rgb_preset(&self, _: RGBKeyboardBacklightPreset) -> Result<(), String> {
            Ok(())
        }
        fn set_spectrum_profile(&self, _: i32) -> Result<(), String> {
            Ok(())
        }
        fn set_spectrum_brightness(&self, _: i32) -> Result<(), String> {
            Ok(())
        }

        fn turn_off_monitors(&self) {
            let mut guard = self
                .monitors_turned_off
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            *guard += 1;
        }

        fn notify(&self, text: &str, _: Option<NotificationOverrides>) {
            let mut guard = self.notifications.lock().unwrap_or_else(|p| p.into_inner());
            guard.push(text.to_string());
        }

        fn show_app(&self) {}
        fn toggle_osd(&self, _: ToggleState) {}
        fn set_fan_max_speed(&self, _: ToggleState) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn golden_csharp_automation_json_roundtrips_with_exact_dollar_type() {
        let csharp_json = r#"{
  "IsEnabled": true,
  "Pipelines": [
    {
      "Id": "11111111-1111-1111-1111-111111111111",
      "IconName": null,
      "Name": null,
      "Trigger": {
        "$type": "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.ACAdapterConnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
      },
      "Steps": [
        {
          "$type": "LenovoLegionToolkit.Lib.Automation.Steps.PowerModeAutomationStep, LenovoLegionToolkit.Lib.Automation",
          "State": "Performance"
        },
        {
          "$type": "LenovoLegionToolkit.Lib.Automation.Steps.RGBKeyboardBacklightAutomationStep, LenovoLegionToolkit.Lib.Automation",
          "State": "Two"
        }
      ],
      "IsExclusive": true,
      "RunOnStartup": false
    },
    {
      "Id": "22222222-2222-2222-2222-222222222222",
      "IconName": null,
      "Name": "Deactivate dGPU",
      "Trigger": null,
      "Steps": [
        {
          "$type": "LenovoLegionToolkit.Lib.Automation.Steps.DeactivateGPUAutomationStep, LenovoLegionToolkit.Lib.Automation",
          "State": "KillApps"
        }
      ],
      "IsExclusive": true,
      "RunOnStartup": false
    }
  ]
}"#;

        let parsed = parse_automation_json(csharp_json)
            .unwrap_or_else(|e| panic!("failed to parse C# automation.json: {e}"));
        assert!(parsed.is_enabled);
        assert_eq!(parsed.pipelines.len(), 2);
        assert_eq!(
            parsed.pipelines[0].trigger,
            Some(AutomationTrigger::AcAdapterConnected)
        );
        assert_eq!(
            parsed.pipelines[0].steps[0],
            AutomationStep::PowerMode {
                state: PowerModeState::Performance
            }
        );
        assert!(parsed.pipelines[1].is_quick_action());
        assert_eq!(
            parsed.pipelines[1].steps[0],
            AutomationStep::DeactivateGpu {
                state: DeactivateGpuStepState::KillApps
            }
        );

        let reencoded = serde_json::to_string_pretty(&parsed)
            .unwrap_or_else(|e| panic!("re-encode failed: {e}"));
        assert!(reencoded.contains("ACAdapterConnectedAutomationPipelineTrigger"));
        assert!(reencoded.contains("PowerModeAutomationStep"));
    }

    #[test]
    fn pluto_step_executes_feeds_run_output_and_respects_startup_and_exclusivity() {
        let backend = Arc::new(MockBackend::default());
        backend
            .set_feature("power-mode", "balance")
            .unwrap_or_else(|e| panic!("{e}"));

        let qa_id = Uuid::new_v4();
        let store = TypedAutomationStore {
            is_enabled: true,
            pipelines: vec![
                AutomationPipeline {
                    id: qa_id,
                    icon_name: None,
                    name: Some("PlutoBoost".to_string()),
                    trigger: None,
                    steps: vec![
                        AutomationStep::PlutoScript {
                            name: Some("boost.pluto".to_string()),
                            source: r#"
                                llt.set_feature("power-mode", "performance")
                                return "mode=" .. llt.get_feature("power-mode")
                            "#
                            .to_string(),
                            timeout_ms: 3000,
                        },
                        AutomationStep::Notification {
                            text: Some("Applied: $RUN_OUTPUT$".to_string()),
                            icon_override: None,
                            color_override: None,
                            text_color_override: None,
                            position_override: None,
                            duration_override: None,
                        },
                    ],
                    is_exclusive: true,
                    run_on_startup: false,
                },
                // Startup pipeline with dangerous TurnOffMonitors step (must be skipped on startup!)
                AutomationPipeline {
                    id: Uuid::new_v4(),
                    icon_name: None,
                    name: Some("StartupSafe".to_string()),
                    trigger: Some(AutomationTrigger::OnStartup),
                    steps: vec![
                        AutomationStep::TurnOffMonitors,
                        AutomationStep::QuickAction {
                            pipeline_id: Some(qa_id),
                        },
                    ],
                    is_exclusive: true,
                    run_on_startup: true,
                },
                // Second startup pipeline blocked by IsExclusive on the first
                AutomationPipeline {
                    id: Uuid::new_v4(),
                    icon_name: None,
                    name: Some("BlockedByExclusive".to_string()),
                    trigger: Some(AutomationTrigger::OnStartup),
                    steps: vec![AutomationStep::PowerMode {
                        state: PowerModeState::Quiet,
                    }],
                    is_exclusive: true,
                    run_on_startup: true,
                },
            ],
        };

        let processor = AutomationProcessor::new(store, backend.clone());
        let ran = processor.process_event(&AutomationEvent::Startup);
        assert_eq!(
            ran.len(),
            1,
            "IsExclusive must stop second startup pipeline"
        );
        assert_eq!(
            *backend
                .monitors_turned_off
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
            0,
            "TurnOffMonitors is dangerous on startup and must be skipped"
        );
        assert_eq!(
            backend.get_feature("power-mode").ok().as_deref(),
            Some("performance")
        );
        assert_eq!(
            *backend
                .notifications
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
            vec!["Applied: mode=performance".to_string()]
        );

        // Quick Action bypasses is_enabled
        processor.set_enabled(false);
        let ctx = processor
            .run_quick_action_by_name("PlutoBoost")
            .unwrap_or_else(|e| panic!("run_quick_action_by_name failed: {e}"));
        assert_eq!(ctx.last_run_output.as_deref(), Some("mode=performance"));
    }
}
