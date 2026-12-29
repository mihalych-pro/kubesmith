use std::path::PathBuf;

use kubesmith_app::commands::FileSelectionPurpose;
use tauri::{Runtime, WebviewWindow};

pub(crate) enum Choice {
    Files,
    SingleFile,
    Folder,
    Destination,
}

impl From<&FileSelectionPurpose> for Choice {
    fn from(purpose: &FileSelectionPurpose) -> Self {
        match purpose {
            FileSelectionPurpose::OpenFiles {} => Self::Files,
            FileSelectionPurpose::CopyFolder { .. } | FileSelectionPurpose::AddFolder {} => {
                Self::Folder
            }
            FileSelectionPurpose::SaveAs { .. } | FileSelectionPurpose::Export { .. } => {
                Self::Destination
            }
        }
    }
}

/// Construct the native sheet on the main thread while the parent is alive.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) async fn pick<R: Runtime>(
    window: WebviewWindow<R>,
    purpose: Choice,
) -> tauri::Result<Option<Vec<PathBuf>>> {
    let (sender, mut receiver) = tauri::async_runtime::channel(1);
    window.clone().run_on_main_thread(move || {
        let dialog = rfd::AsyncFileDialog::new()
            .set_parent(&window)
            .set_show_hidden_files(true);
        let task = match purpose {
            Choice::Files => {
                let files = dialog.pick_files();
                tauri::async_runtime::spawn(async move {
                    files
                        .await
                        .map(|files| files.into_iter().map(|f| f.path().to_owned()).collect())
                })
            }
            Choice::Folder => {
                let folder = dialog.pick_folder();
                tauri::async_runtime::spawn(async move {
                    folder.await.map(|folder| vec![folder.path().to_owned()])
                })
            }
            Choice::SingleFile => {
                let file = dialog.pick_file();
                tauri::async_runtime::spawn(async move {
                    file.await.map(|file| vec![file.path().to_owned()])
                })
            }
            Choice::Destination => {
                let file = dialog.save_file();
                tauri::async_runtime::spawn(async move {
                    file.await.map(|file| vec![file.path().to_owned()])
                })
            }
        };
        let _ = sender.try_send(task);
    })?;
    match receiver.recv().await {
        Some(task) => task.await,
        None => Err(tauri::Error::FailedToReceiveMessage),
    }
}

/// Use Tauri's GTK thread for the whole dialog lifetime.
#[cfg(target_os = "linux")]
pub(crate) async fn pick<R: Runtime>(
    window: WebviewWindow<R>,
    purpose: Choice,
) -> tauri::Result<Option<Vec<PathBuf>>> {
    use gtk::{FileChooserAction, FileChooserNative, ResponseType, glib, prelude::*};

    let (sender, mut receiver) = tauri::async_runtime::channel(1);
    window.clone().run_on_main_thread(move || {
        let parent = match window.gtk_window() {
            Ok(parent) => parent,
            Err(error) => {
                let _ = sender.try_send(Err(error));
                return;
            }
        };
        let action = match purpose {
            Choice::Files | Choice::SingleFile => FileChooserAction::Open,
            Choice::Folder => FileChooserAction::SelectFolder,
            Choice::Destination => FileChooserAction::Save,
        };
        let chooser = FileChooserNative::new(None, Some(&parent), action, None, None);
        chooser.set_modal(true);
        chooser.set_local_only(true);
        chooser.set_show_hidden(true);
        chooser.set_select_multiple(matches!(purpose, Choice::Files));
        glib::MainContext::default().spawn_local(async move {
            let paths =
                (chooser.run_future().await == ResponseType::Accept).then(|| chooser.filenames());
            chooser.destroy();
            let _ = sender.try_send(Ok(paths));
        });
    })?;
    receiver
        .recv()
        .await
        .ok_or(tauri::Error::FailedToReceiveMessage)?
}

pub(crate) fn read_ca(path: PathBuf) -> Option<String> {
    use kubesmith_core::cluster_editor::{MAX_PEM_BYTES, validate_pem};
    use std::{fs, io::Read};

    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_PEM_BYTES as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_PEM_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    validate_pem(&bytes).ok()?;
    String::from_utf8(bytes).ok()
}

#[derive(Clone, Copy)]
pub(crate) enum UserMaterial {
    Token,
    Certificate,
    Key,
}

impl UserMaterial {
    pub(crate) fn from_kind(value: &str) -> Option<Self> {
        match value {
            "token" => Some(Self::Token),
            "certificate" => Some(Self::Certificate),
            "key" => Some(Self::Key),
            _ => None,
        }
    }
}

pub(crate) fn read_user_material(path: PathBuf, kind: UserMaterial) -> Option<String> {
    use kubesmith_core::{
        files::{ReadLimit, read},
        inspect::{
            base64::decode_data_field,
            user_credentials::{MAX_MATERIAL_BYTES, MAX_TOKEN_LEN},
        },
    };

    let limit = match kind {
        UserMaterial::Token => MAX_TOKEN_LEN,
        UserMaterial::Certificate | UserMaterial::Key => 8 * 1024 * 1024,
    };
    let (text, _) = read(&path, ReadLimit::new(limit as u64)).ok()?;
    if matches!(kind, UserMaterial::Token) {
        return Some(text);
    }

    if text.trim_start().starts_with("-----BEGIN ") {
        return (text.len() <= MAX_MATERIAL_BYTES).then_some(text);
    }

    let encoded = text
        .bytes()
        .filter(|byte| !matches!(byte, b'\r' | b'\n'))
        .count();
    if encoded == 0 || encoded > MAX_MATERIAL_BYTES / 3 * 4 {
        return None;
    }
    decode_data_field(&text).ok()?;
    Some(text)
}
