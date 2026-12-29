use kubesmith_app::{
    AppError,
    commands::{self, BrowserTransferContext, YamlEditorContext},
};
use serde::de::DeserializeOwned;

#[derive(Clone, Copy)]
pub(super) enum YamlEditor {
    View,
    Problems,
    Review,
    Apply,
    QuickFix,
    Undo,
    Redo,
}

pub(super) fn execute(
    context: &BrowserTransferContext,
    operation: YamlEditor,
    bytes: &[u8],
) -> Result<serde_json::Result<Vec<u8>>, AppError> {
    let context = YamlEditorContext::browser(context);
    Ok(match operation {
        YamlEditor::View => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::yaml_view(&context, args)?.wait()?)
        }
        YamlEditor::Problems => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::yaml_problems(&context, args)?.wait()?)
        }
        YamlEditor::Review => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::yaml_review(&context, args)?.wait()?)
        }
        YamlEditor::Apply => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::yaml_apply(&context, args)?.wait()?)
        }
        YamlEditor::QuickFix => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::yaml_quick_fix(&context, args)?.wait()?)
        }
        YamlEditor::Undo => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::yaml_undo(&context, args)?.wait()?)
        }
        YamlEditor::Redo => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::yaml_redo(&context, args)?.wait()?)
        }
    })
}

fn decode<T: DeserializeOwned>(context: &YamlEditorContext, bytes: &[u8]) -> Result<T, AppError> {
    let invalid = || commands::yaml_invalid_input(context);
    let args = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let shape = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    commands::yaml_named(&shape)
        .then_some(args)
        .ok_or_else(invalid)
}
