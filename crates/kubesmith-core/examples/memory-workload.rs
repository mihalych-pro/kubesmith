//! Measure core parsing and editing on fictional documents.

use std::time::Instant;

use kubesmith_core::model::{History, Operation, RootField};
use kubesmith_core::yaml::Scalar;

fn document_with_size(target: usize) -> String {
    let mut text = String::from(
        "kind: Config\napiVersion: v1\npreferences:\n  colors: false\nclusters: []\nusers: []\ncontexts: []\n",
    );
    while text.len() + 72 < target {
        text.push_str("# fictional padding kept for the round-trip workload measurement only\n");
    }
    text
}

fn main() {
    for target in [48 * 1024, 305 * 1024, 6 * 1024 * 1024] {
        let input = document_with_size(target);
        let parse_start = Instant::now();
        let model = kubesmith_core::model::Kubeconfig::parse(&input).expect("fixture parses");
        let parse_ms = parse_start.elapsed().as_millis();
        let mut history = History::new(model, 2);

        let edit_start = Instant::now();
        history
            .apply(&Operation::SetRootField {
                field: RootField::PreferencesColors,
                value: Scalar::Bool(true),
            })
            .expect("fixture edit applies");
        let edit_ms = edit_start.elapsed().as_millis();
        let edited = history.model().document().render();
        assert!(edited.starts_with("kind: Config\n"));
        assert!(edited.contains("colors: true"));

        let history_start = Instant::now();
        history.undo().expect("undo reads");
        history.redo().expect("redo reads");
        let history_ms = history_start.elapsed().as_millis();
        let output = history.model().document().render();
        assert!(output.contains("colors: true"));

        println!(
            "{{\"bytes\":{},\"parse_ms\":{},\"edit_ms\":{},\"undo_redo_ms\":{}}}",
            input.len(),
            parse_ms,
            edit_ms,
            history_ms
        );
    }
}
