// Use the Windows GUI subsystem in release builds. Then Windows opens no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

use kubesmith_app::host::HostInputs;
use kubesmith_core::cli::GuiArgs;
use kubesmith_core::{schema::Language, settings::LanguageSetting};

/// The exit code of a usage error.
const USAGE_EXIT_CODE: u8 = 2;

fn main() -> ExitCode {
    // Read the arguments before the window opens. Help, version and usage errors open no window.
    let args = match GuiArgs::try_parse_process() {
        Ok(args) => args,
        Err(error) => {
            // A failed write, for example to a closed pipe, cannot be reported.
            let _ = error.print();
            return ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(USAGE_EXIT_CODE));
        }
    };
    let host = match HostInputs::from_process(args.common).load() {
        Ok(host) => host,
        Err(error) => {
            eprintln!("kubesmith-gui: {error}");
            return ExitCode::from(USAGE_EXIT_CODE);
        }
    };
    for problem in host.settings().problems() {
        eprintln!("kubesmith-gui: warning: {problem}");
    }
    let language = match host.settings().language().value {
        LanguageSetting::System => Language::En,
        LanguageSetting::Fixed(language) => language,
    };
    match kubesmith_gui_lib::run(host) {
        Ok(status) => u8::try_from(status).map_or(ExitCode::FAILURE, ExitCode::from),
        Err(error) => {
            eprintln!("kubesmith-gui: {}", error.message(language));
            ExitCode::FAILURE
        }
    }
}
