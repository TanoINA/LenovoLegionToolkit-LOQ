#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tracing_subscriber::EnvFilter;

fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(err) = llt_ui::run_app(args) {
        tracing::error!("Lenovo Legion Toolkit exited with error: {}", err);
        std::process::exit(1);
    }
}
