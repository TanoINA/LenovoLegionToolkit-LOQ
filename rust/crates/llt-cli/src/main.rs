use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use llt_ipc::{IpcClient, IpcError, IpcOperation, IpcRequest, PIPE_NAME};

#[derive(Debug, Parser)]
#[command(
    name = "llt",
    version,
    about = "Utility that controls Lenovo Legion Toolkit from command line.\n\nLenovo Legion Toolkit must be running in the background and CLI setting must be turned on for this utility to work."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Run Quick Action
    #[command(name = "quickAction", visible_alias = "qa")]
    QuickAction(QuickActionArgs),

    /// Control features
    #[command(name = "feature", visible_alias = "f")]
    Feature(FeatureArgs),

    /// Control Spectrum backlight
    #[command(name = "spectrum", visible_alias = "s")]
    Spectrum {
        #[command(subcommand)]
        sub: SpectrumCommands,
    },

    /// Control RGB backlight preset
    #[command(name = "rgb", visible_alias = "r")]
    Rgb {
        #[command(subcommand)]
        sub: RgbCommands,
    },
}

#[derive(Debug, Args)]
struct QuickActionArgs {
    /// Name of the Quick Action
    name: Option<String>,
    /// List available Quick Actions
    #[arg(short = 'l', long = "list")]
    list: bool,
}

#[derive(Debug, Args)]
struct FeatureArgs {
    /// List available features
    #[arg(short = 'l', long = "list")]
    list: bool,

    #[command(subcommand)]
    sub: Option<FeatureSubcommand>,
}

#[derive(Debug, Subcommand)]
enum FeatureSubcommand {
    /// Get value of a feature
    #[command(name = "get", visible_alias = "g")]
    Get {
        /// Name of the feature
        name: String,
    },

    /// Set value of a feature
    #[command(name = "set", visible_alias = "s")]
    Set {
        /// Name of the feature
        name: String,
        /// Value of the feature
        value: Option<String>,
        /// List available feature values
        #[arg(short = 'l', long = "list")]
        list: bool,
    },
}

#[derive(Debug, Subcommand)]
enum SpectrumCommands {
    /// Control Spectrum backlight profile
    #[command(name = "profile", visible_alias = "p")]
    Profile {
        #[command(subcommand)]
        action: SpectrumProfileAction,
    },
    /// Control Spectrum brightness
    #[command(name = "brightness", visible_alias = "b")]
    Brightness {
        #[command(subcommand)]
        action: SpectrumBrightnessAction,
    },
}

#[derive(Debug, Subcommand)]
enum SpectrumProfileAction {
    /// Get current Spectrum profile
    #[command(name = "get", visible_alias = "g")]
    Get,
    /// Set current Spectrum profile
    #[command(name = "set", visible_alias = "s")]
    Set {
        /// Profile to set
        profile: i32,
    },
}

#[derive(Debug, Subcommand)]
enum SpectrumBrightnessAction {
    /// Get current Spectrum brightness
    #[command(name = "get", visible_alias = "g")]
    Get,
    /// Set current Spectrum brightness
    #[command(name = "set", visible_alias = "s")]
    Set {
        /// Brightness to set
        brightness: i32,
    },
}

#[derive(Debug, Subcommand)]
enum RgbCommands {
    /// Get current RGB preset
    #[command(name = "get", visible_alias = "g")]
    Get,
    /// Set current RGB preset
    #[command(name = "set", visible_alias = "s")]
    Set {
        /// Preset to set
        preset: i32,
    },
}

enum CliOutcome {
    Print(String),
    Silent,
}

fn dispatch(cli: Cli, client: &IpcClient) -> Result<CliOutcome, CliFailure> {
    match cli.command {
        Commands::QuickAction(args) => {
            if args.list {
                let res = client.send_query(&IpcRequest::new(IpcOperation::ListQuickActions))?;
                Ok(CliOutcome::Print(res))
            } else if let Some(name) = args.name {
                client.send_checked(&IpcRequest::with_name(IpcOperation::QuickAction, name))?;
                Ok(CliOutcome::Silent)
            } else {
                Err(CliFailure::Validation(
                    "name or --list should be specified".to_string(),
                ))
            }
        }
        Commands::Feature(args) => match args.sub {
            Some(FeatureSubcommand::Get { name }) => {
                let res = client
                    .send_query(&IpcRequest::with_name(IpcOperation::GetFeatureValue, name))?;
                Ok(CliOutcome::Print(res))
            }
            Some(FeatureSubcommand::Set { name, value, list }) => {
                if list {
                    let res = client.send_query(&IpcRequest::with_name(
                        IpcOperation::ListFeatureValues,
                        name,
                    ))?;
                    Ok(CliOutcome::Print(res))
                } else {
                    client.send_checked(&IpcRequest::with_name_value(
                        IpcOperation::SetFeatureValue,
                        name,
                        value,
                    ))?;
                    Ok(CliOutcome::Silent)
                }
            }
            None => {
                if args.list {
                    let res = client.send_query(&IpcRequest::new(IpcOperation::ListFeatures))?;
                    Ok(CliOutcome::Print(res))
                } else {
                    Err(CliFailure::Validation(
                        "get, set or --list should be specified".to_string(),
                    ))
                }
            }
        },
        Commands::Spectrum { sub } => match sub {
            SpectrumCommands::Profile { action } => match action {
                SpectrumProfileAction::Get => {
                    let res =
                        client.send_query(&IpcRequest::new(IpcOperation::GetSpectrumProfile))?;
                    Ok(CliOutcome::Print(res))
                }
                SpectrumProfileAction::Set { profile } => {
                    client.send_checked(&IpcRequest::with_value(
                        IpcOperation::SetSpectrumProfile,
                        profile.to_string(),
                    ))?;
                    Ok(CliOutcome::Silent)
                }
            },
            SpectrumCommands::Brightness { action } => match action {
                SpectrumBrightnessAction::Get => {
                    let res =
                        client.send_query(&IpcRequest::new(IpcOperation::GetSpectrumBrightness))?;
                    Ok(CliOutcome::Print(res))
                }
                SpectrumBrightnessAction::Set { brightness } => {
                    client.send_checked(&IpcRequest::with_value(
                        IpcOperation::SetSpectrumBrightness,
                        brightness.to_string(),
                    ))?;
                    Ok(CliOutcome::Silent)
                }
            },
        },
        Commands::Rgb { sub } => match sub {
            RgbCommands::Get => {
                let res = client.send_query(&IpcRequest::new(IpcOperation::GetRGBPreset))?;
                Ok(CliOutcome::Print(res))
            }
            RgbCommands::Set { preset } => {
                client.send_checked(&IpcRequest::with_value(
                    IpcOperation::SetRGBPreset,
                    preset.to_string(),
                ))?;
                Ok(CliOutcome::Silent)
            }
        },
    }
}

enum CliFailure {
    Validation(String),
    Ipc(IpcError),
}

impl From<IpcError> for CliFailure {
    fn from(value: IpcError) -> Self {
        Self::Ipc(value)
    }
}

fn exit_with_code(code: i32) -> ExitCode {
    // Match exact C# exit codes (-1, -2, -99, 1, 0) on Windows via std::process::exit.
    std::process::exit(code);
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(err) => {
            let is_help_or_ver = matches!(
                err.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            );
            let _ = err.print();
            return if is_help_or_ver {
                ExitCode::SUCCESS
            } else {
                exit_with_code(1)
            };
        }
    };

    let client = IpcClient::new(PIPE_NAME);
    match dispatch(cli, &client) {
        Ok(CliOutcome::Print(text)) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Ok(CliOutcome::Silent) => ExitCode::SUCCESS,
        Err(CliFailure::Validation(msg)) => {
            eprintln!("{msg}");
            exit_with_code(1)
        }
        Err(CliFailure::Ipc(IpcError::ConnectFailed)) => {
            eprintln!(
                "Failed to connect. Make sure that Lenovo Legion Toolkit is running in background and CLI is enabled in Settings."
            );
            exit_with_code(-1)
        }
        Err(CliFailure::Ipc(IpcError::Remote(msg))) => {
            eprintln!("{msg}");
            exit_with_code(-2)
        }
        Err(CliFailure::Ipc(other)) => {
            eprintln!("{other}");
            exit_with_code(-99)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_all_commands_and_aliases() {
        assert!(Cli::try_parse_from(["llt", "qa", "--list"]).is_ok());
        assert!(Cli::try_parse_from(["llt", "quickAction", "GameBoost"]).is_ok());
        assert!(Cli::try_parse_from(["llt", "f", "-l"]).is_ok());
        assert!(Cli::try_parse_from(["llt", "feature", "g", "power-mode"]).is_ok());
        assert!(Cli::try_parse_from(["llt", "feature", "s", "power-mode", "quiet"]).is_ok());
        assert!(Cli::try_parse_from(["llt", "feature", "set", "power-mode", "--list"]).is_ok());
        assert!(Cli::try_parse_from(["llt", "s", "p", "g"]).is_ok());
        assert!(Cli::try_parse_from(["llt", "spectrum", "profile", "set", "2"]).is_ok());
        assert!(Cli::try_parse_from(["llt", "s", "b", "s", "3"]).is_ok());
        assert!(Cli::try_parse_from(["llt", "r", "g"]).is_ok());
        assert!(Cli::try_parse_from(["llt", "rgb", "set", "1"]).is_ok());
    }
}
