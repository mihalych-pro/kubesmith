use kubesmith_app::{
    AppError,
    commands::{self, BrowserTransferContext, UserContext},
};
use serde::de::DeserializeOwned;

#[derive(Clone, Copy)]
pub(super) enum User {
    Detail,
    Apply,
    Inspect,
    Reveal,
    Preset,
    Presets,
}

pub(super) fn execute(
    context: &BrowserTransferContext,
    operation: User,
    bytes: &[u8],
) -> Result<serde_json::Result<Vec<u8>>, AppError> {
    let context = UserContext::browser(context);
    Ok(match operation {
        User::Detail => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::user_detail(&context, args)?.wait()?)
        }
        User::Apply => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::user_apply(&context, args)?.wait()?)
        }
        User::Inspect => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::user_inspect(&context, args)?.wait()?)
        }
        User::Reveal => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::user_reveal(&context, args)?.wait()?)
        }
        User::Preset => {
            let args = decode(&context, bytes)?;
            serde_json::to_vec(&commands::user_preset(&context, args)?.wait()?)
        }
        User::Presets => serde_json::to_vec(&commands::user_preset_catalog()),
    })
}

fn decode<T: DeserializeOwned>(context: &UserContext, bytes: &[u8]) -> Result<T, AppError> {
    let invalid = || commands::user_invalid_input(context);
    // Decode the original bytes to reject duplicate fields.
    let args = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let shape = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    commands::user_named(&shape)
        .then_some(args)
        .ok_or_else(invalid)
}
