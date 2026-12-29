//! Write the shared UI texts to a JSON file.
//!
//! ```text
//! cargo run --locked --package kubesmith-core --example export-ui-texts -- gui/src/generated/ui-texts.json
//! ```

use std::error::Error;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use kubesmith_core::i18n::ui;
use tempfile::NamedTempFile;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(output), None) = (args.next(), args.next()) else {
        eprintln!("usage: export-ui-texts OUTPUT_FILE");
        return ExitCode::from(2);
    };
    let output = Path::new(&output);
    match write_texts(output) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("export-ui-texts: {}: {error}", output.display());
            ExitCode::FAILURE
        }
    }
}

fn write_texts(output: &Path) -> Result<(), Box<dyn Error>> {
    let json = ui::export_json()?;
    let directory = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(directory)?;
    let mut temporary = NamedTempFile::new_in(directory)?;
    temporary.write_all(&json)?;
    temporary.persist(output)?;
    Ok(())
}
