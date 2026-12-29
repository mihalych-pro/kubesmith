use kubesmith_app::{
    AppError,
    commands::{self, BrowserTransferContext, ContextEditorContext},
};
use serde::de::DeserializeOwned;

#[derive(Clone, Copy)]
pub(super) enum ContextEditor {
    Detail,
    Links,
    Apply,
    SetCurrent,
    Undo,
    Redo,
    SuggestName,
}

pub(super) fn execute(
    context: &BrowserTransferContext,
    operation: ContextEditor,
    bytes: &[u8],
) -> Result<serde_json::Result<Vec<u8>>, AppError> {
    let context = ContextEditorContext::browser(context);
    Ok(match operation {
        ContextEditor::Detail => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::context_detail(&context, args)?.wait()?)
        }
        ContextEditor::Links => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::context_links(&context, args)?.wait()?)
        }
        ContextEditor::Apply => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::context_apply(&context, args)?.wait()?)
        }
        ContextEditor::SetCurrent => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::context_set_current(&context, args)?.wait()?)
        }
        ContextEditor::Undo => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::context_undo(&context, args)?.wait()?)
        }
        ContextEditor::Redo => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::context_redo(&context, args)?.wait()?)
        }
        ContextEditor::SuggestName => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::context_suggest_name(&context, args)?.wait()?)
        }
    })
}

fn decode<T: DeserializeOwned>(
    context: &ContextEditorContext,
    bytes: &[u8],
) -> Result<T, AppError> {
    let invalid = || commands::context_invalid_input(context);
    // Decode the original bytes to reject duplicate fields.
    let args = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let shape = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    commands::context_named(&shape)
        .then_some(args)
        .ok_or_else(invalid)
}
