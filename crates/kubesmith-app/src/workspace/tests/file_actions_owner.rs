use super::*;
use crate::{AppError, commands::*};
use kubesmith_core::i18n::{self, Language};
use serde_json::{Value, json};

struct Client {
    context: FileActionContext,
    workspace: String,
}
impl Client {
    fn new(harness: &Harness) -> Self {
        Self {
            context: FileActionContext::new(harness.owner()).unwrap(),
            workspace: harness.ready().workspace_id().token(),
        }
    }
    fn submit(&self, action: FileCommand) -> Result<FileTicket, AppError> {
        file_submit(
            &self.context,
            FileSubmitArgs {
                workspace_id: self.workspace.clone(),
                action,
            },
        )
    }
    fn finish(&self, ticket: FileTicket) -> Result<FileCompletion, AppError> {
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < WAIT);
            match file_poll(&self.context, ticket.clone())? {
                FileCompletion::Pending => std::thread::sleep(Duration::from_millis(1)),
                done => return Ok(done),
            }
        }
    }
    fn call(&self, action: FileCommand) -> FileCompletion {
        self.finish(self.submit(action).unwrap()).unwrap()
    }
    fn preview(&self, path: PathBuf) -> FileCompletion {
        let selected = self
            .context
            .select(FileSelectionPurpose::OpenFiles {}, vec![path])
            .unwrap();
        self.call(FileCommand::Preview {
            selection: selected.handle,
        })
    }
    fn resolve(&self, decision: String, answer: FileAnswerDto) -> FileCompletion {
        self.call(FileCommand::Resolve { decision, answer })
    }
    fn reset(&self) {
        let ticket = file_reset(&self.context).unwrap();
        assert_eq!(ticket, file_reset(&self.context).unwrap());
        assert!(matches!(self.finish(ticket), Ok(FileCompletion::Reset)));
    }
}

fn new() -> FileCommand {
    FileCommand::New { name: "new".into() }
}
fn subject(snapshot: &WorkspaceSnapshot) -> FileSubjectDto {
    let doc = document(snapshot);
    FileSubject {
        id: doc.id,
        revision: doc.revision,
    }
    .into()
}
fn wire(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

#[test]
fn rejects_browser_foreign_scope_forged_decisions_and_stopped_sessions() {
    let folder = Folder::new();
    let web = Harness::new(browser(&folder), false, |_| false);
    web.ready();
    assert!(FileActionContext::new(web.owner()).is_err());
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    assert!(FileActionContext::new(h.owner()).is_err());
    let foreign = web.ready().workspace_id().token();
    assert!(
        file_submit(
            &client.context,
            FileSubmitArgs {
                workspace_id: foreign,
                action: new()
            }
        )
        .is_err()
    );
    assert!(
        client
            .submit(FileCommand::Resolve {
                decision: "unissued".into(),
                answer: FileAnswerDto::DiscardExit
            })
            .is_err()
    );
    assert!(!client.context.take_exit_grant());
    assert!(h.cache().snapshot().projection.documents.is_empty());
    let handle = h.owner().submission();
    h.owner().request_stop();
    assert!(client.submit(new()).is_err());
    assert!(matches!(
        handle.submit(OwnerRequest::File(FileOperation::Reset)),
        Err(OwnerError::Stopped)
    ));
}

#[test]
fn ticket_is_exclusive_scoped_and_consumed_once() {
    let folder = Folder::new();
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    let ticket = client.submit(new()).unwrap();
    let other = client.context.clone();
    assert!(client.submit(new()).is_err());
    assert!(other.request_exit().is_err());
    for wrong in [
        FileTicket {
            workspace_id: "foreign".into(),
            ..ticket.clone()
        },
        FileTicket {
            ticket: "foreign".into(),
            ..ticket.clone()
        },
    ] {
        assert!(file_poll(&other, wrong).is_err());
    }
    let parsed: FileTicket = file_decode(&other, wire(&ticket)).unwrap();
    assert_eq!(parsed, ticket);
    assert!(matches!(
        client.finish(parsed),
        Ok(FileCompletion::Opened { .. })
    ));
    assert!(file_poll(&other, ticket).is_err());
    assert_eq!(h.cache().snapshot().projection.documents.len(), 1);
    h.owner().cancel();
    assert!(client.submit(new()).is_err());
    assert!(client.context.request_exit().is_err());
}

#[test]
fn malformed_ipc_never_echoes_request_in_all_five_languages() {
    let folder = Folder::new();
    for lang in Language::ALL {
        let loaded =
            settings::load(&folder.env(), Overrides::default().with_language(lang)).unwrap();
        let h = Harness::new(
            OwnerStart::LoadedLocal {
                settings: loaded,
                inputs: folder.inputs(),
            },
            false,
            |_| false,
        );
        let client = Client::new(&h);
        let label = i18n::text(i18n::ui::AREA, "file-error-invalid-input", lang)
            .unwrap()
            .field("label")
            .unwrap();
        for action in [
            json!({"kind":"exit","secret":"fictional-body"}),
            json!({"kind":"paste","name":"input","text":{"bad":"fictional-body"}}),
            json!({"kind":"paste","name":"input","text":"fictional-body","allowErrors":true}),
            json!({"kind":"new","name":"input","readOnly":false}),
            json!({"kind":"save-as","path":"fictional-body","subject":{"id":{"workspaceId":"x","sequence":"1"},"revision":"1"}}),
        ] {
            let value = json!({"workspaceId":client.workspace,"action":action});
            let error = file_decode::<FileSubmitArgs>(&client.context, &value).unwrap_err();
            assert_eq!(
                wire(&error),
                json!({"kind":"invalid-input","message":label})
            );
            assert!(!format!("{error:?}").contains("fictional-body"));
        }
        for kind in ["open-files", "add-folder"] {
            let purpose: FileSelectionPurpose =
                file_decode(&client.context, json!({"kind":kind})).unwrap();
            assert_eq!(wire(purpose), json!({"kind":kind}));
            assert!(
                file_decode::<FileSelectionPurpose>(
                    &client.context,
                    &json!({"kind":kind,"paths":["fictional-body"]})
                )
                .is_err()
            );
        }
        assert!(h.cache().snapshot().projection.documents.is_empty());
    }
}

#[test]
fn invisible_paste_and_invalid_input_do_not_publish_payloads() {
    let folder = Folder::new();
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    let marker = "fictional-private-token";
    let args = json!({"workspaceId":client.workspace,"action":{"kind":"paste","name":"literal  input","text":format!("kind: Config\nusers: [{{name: reader, user: {{token: {marker}}}}}]\n")}});
    let input: FileSubmitArgs = file_decode(&client.context, &args).unwrap();
    assert!(!format!("{:?} {:?}", input, input.action).contains(marker));
    let ticket = file_submit(&client.context, input).unwrap();
    let completion = client.finish(ticket).unwrap();
    assert!(matches!(completion, FileCompletion::Opened { .. }));
    let reader = WorkspaceReadContext::new(h.cache(), WorkspaceReadScope::Desktop);
    let snapshot = wire(workspace_snapshot(&reader).unwrap());
    assert_eq!(snapshot["documents"][0]["displayName"], "literal  input");
    let changes = wire(
        workspace_changes(
            &reader,
            WorkspaceChangesArgs {
                workspace_id: client.workspace.clone(),
                cursor: "0".into(),
            },
        )
        .unwrap(),
    );
    for reply in [snapshot, changes, wire(completion)] {
        assert!(!reply.to_string().contains(marker));
    }
    let before = h.cache().snapshot().projection.documents.len();
    let ticket = client
        .submit(FileCommand::Paste {
            name: "too-large".into(),
            text: marker.repeat(300_000),
        })
        .unwrap();
    let error = client.finish(ticket).unwrap_err();
    assert!(!format!("{error:?}").contains(marker));
    assert_eq!(h.cache().snapshot().projection.documents.len(), before);
}

#[test]
fn large_canonical_subjects_are_exact_and_the_worker_rechecks_the_revision() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", CONFIG);
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    let mut snapshot = (*h.cache().snapshot()).clone();
    snapshot.projection.documents[0].revision = DocumentRevision(9_007_199_254_740_993);
    let expected = subject(&snapshot);
    h.cache().publish(snapshot);
    let selection = client
        .context
        .select(
            FileSelectionPurpose::SaveAs {
                subject: expected.clone(),
            },
            vec![folder.path("copy")],
        )
        .unwrap();
    assert_eq!(wire(&expected)["revision"], "9007199254740993");
    for bad in [
        "0",
        "01",
        " 1",
        "+1",
        "1.0",
        "18446744073709551616",
        "9007199254740992",
    ] {
        let mut subject = expected.clone();
        subject.revision = bad.to_owned();
        assert!(client.submit(FileCommand::Save { subject }).is_err());
    }
    let mut foreign = expected.clone();
    foreign.id.workspace_id = "foreign".into();
    assert!(
        client
            .submit(FileCommand::Save { subject: foreign })
            .is_err()
    );
    let ticket = client
        .submit(FileCommand::SaveAs {
            subject: expected,
            selection: selection.handle,
        })
        .unwrap();
    assert!(client.finish(ticket).is_err());
    assert!(!folder.path("copy").exists());
    assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
}

#[test]
fn folder_selection_cannot_be_used_as_a_file_and_reports_the_reconciled_generation() {
    let folder = Folder::new();
    let added = folder.write("other/config", CONFIG);
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    let selected = client
        .context
        .select(
            FileSelectionPurpose::AddFolder {},
            vec![folder.path("other")],
        )
        .unwrap();
    let selection = selected.handle;
    assert!(
        client
            .submit(FileCommand::Preview {
                selection: selection.clone()
            })
            .is_err()
    );
    let FileCompletion::FolderQueued { generation } = client.call(FileCommand::AddFolder {
        selection: selection.clone(),
    }) else {
        panic!("folder")
    };
    assert!(client.submit(FileCommand::AddFolder { selection }).is_err());
    let generation = generation.parse::<u64>().unwrap();
    h.until(|snapshot| {
        !snapshot.progress.reconciliation_pending
            && matches!(snapshot.monitor, MonitorState::Ready { generation: next, .. } if next >= generation)
            && snapshot.projection.documents.iter().any(|d| d.target.as_ref() == Some(&added))
    });
}

#[test]
fn copy_review_cannot_write_after_folder_switch_and_requires_acknowledgement() {
    let folder = Folder::new();
    let a = folder.path("home/.kube");
    let b = folder.path("output");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir(&b).unwrap();
    let source = folder.write("literal  name", "kind: Config\ncurrent-context: dangling\n");
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    let FileCompletion::Preview {
        review,
        files,
        folder: Some(default),
    } = client.preview(source.clone())
    else {
        panic!("preview")
    };
    assert_eq!(files[0].name, "literal  name");
    let plan = |folder: String| {
        let FileCompletion::Copies { plan, .. } = client.call(FileCommand::PlanCopies {
            review: review.clone(),
            folder,
            names: vec![None],
        }) else {
            panic!("plan")
        };
        plan
    };
    let stale = plan(default.handle);
    let purpose = FileSelectionPurpose::CopyFolder {
        review: review.clone(),
    };
    assert!(client.context.select(purpose.clone(), vec![]).is_err());
    let selected = client.context.select(purpose, vec![b.clone()]).unwrap();
    assert!(
        client
            .submit(FileCommand::Copy {
                review: review.clone(),
                plan: stale
            })
            .is_err()
    );
    let current = plan(selected.handle);
    let FileCompletion::CopyValidation { decision, errors } = client.call(FileCommand::Copy {
        review,
        plan: current,
    }) else {
        panic!("validation")
    };
    assert!(errors > 0);
    assert!(!b.join("literal  name").exists());
    let result = client.resolve(decision.clone(), FileAnswerDto::Acknowledge);
    assert!(matches!(result, FileCompletion::Committed { items }
            if matches!(items.as_slice(), [FileItemDto::Opened { .. }])));
    assert!(
        client
            .submit(FileCommand::Resolve {
                decision,
                answer: FileAnswerDto::Acknowledge
            })
            .is_err()
    );
    assert_eq!(
        fs::read(b.join("literal  name")).unwrap(),
        fs::read(source).unwrap()
    );
    assert!(!a.join("literal  name").exists());
}

#[cfg(unix)]
#[test]
fn native_non_utf8_paths_do_not_round_trip_through_display() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    let folder = Folder::new();
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    let name = OsString::from_vec(b"test-\xff.yaml".to_vec());
    let source = folder.path("input");
    let output = folder.path("output");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&output).unwrap();
    // A real file with the lossy display name must not supply the contents.
    fs::write(source.join(name.to_string_lossy().as_ref()), CONFIG).unwrap();
    let FileCompletion::Preview { review, files, .. } = client.preview(source.join(&name)) else {
        panic!("preview")
    };
    assert!(matches!(files[0].class, ClassDto::Unreadable { .. }));
    assert!(matches!(
        client.call(FileCommand::Cancel { review }),
        FileCompletion::Cancelled
    ));
    // APFS rejects invalid UTF-8 filenames.
    if cfg!(target_os = "macos") {
        return;
    }
    fs::write(source.join(&name), CONFIG).unwrap();
    let FileCompletion::Preview { review, files, .. } = client.preview(source.join(&name)) else {
        panic!("preview")
    };
    assert!(files[0].path.contains('\u{fffd}'));
    let selected = client
        .context
        .select(
            FileSelectionPurpose::CopyFolder {
                review: review.clone(),
            },
            vec![output.clone()],
        )
        .unwrap();
    let FileCompletion::Copies { plan, .. } = client.call(FileCommand::PlanCopies {
        review: review.clone(),
        folder: selected.handle,
        names: vec![None],
    }) else {
        panic!("copies")
    };
    let result = client.call(FileCommand::Copy { review, plan });
    assert!(matches!(result, FileCompletion::Committed { .. }));
    assert_eq!(fs::read_to_string(output.join(&name)).unwrap(), CONFIG);
    assert!(!output.join(name.to_string_lossy().as_ref()).exists());
}

#[test]
fn lost_client_cannot_replay_a_write_and_cache_reads_stay_live() {
    let folder = Folder::new();
    let a = folder.write("home/.kube/config", CONFIG);
    let b = folder.path("b");
    let (entered_tx, entered_rx) = mpsc::channel();
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let signal = Arc::clone(&release);
    let h = Harness::new(local(&folder), false, move |point| {
        if point == Checkpoint::Turn {
            let tx = entered_tx.clone();
            let signal = Arc::clone(&signal);
            crate::workspace::storage::injected_failure::before(move || {
                tx.send(()).unwrap();
                let (lock, wake) = &*signal;
                let result = wake
                    .wait_timeout_while(lock.lock().unwrap(), WAIT, |go| !*go)
                    .unwrap();
                assert!(*result.0, "release before deadline");
            });
        }
        false
    });
    let client = Client::new(&h);
    let initial = h.ready();
    let subject = subject(&initial);
    let selection = client
        .context
        .select(
            FileSelectionPurpose::SaveAs {
                subject: subject.clone(),
            },
            vec![b.clone()],
        )
        .unwrap()
        .handle;
    let save = || FileCommand::SaveAs {
        subject: subject.clone(),
        selection: selection.clone(),
    };
    let ticket = client.submit(save()).unwrap();
    entered_rx.recv_timeout(WAIT).unwrap();
    assert!(matches!(
        file_poll(&client.context, ticket.clone()),
        Ok(FileCompletion::Pending)
    ));
    let reader = WorkspaceReadContext::new(h.cache(), WorkspaceReadScope::Desktop);
    assert_eq!(
        workspace_snapshot(&reader).unwrap().documents[0]
            .target
            .as_deref(),
        a.to_str()
    );
    workspace_changes(
        &reader,
        WorkspaceChangesArgs {
            workspace_id: client.workspace.clone(),
            cursor: "0".into(),
        },
    )
    .unwrap();
    assert!(client.context.request_exit().is_err());
    assert!(client.submit(save()).is_err());
    let reset = file_reset(&client.context).unwrap();
    assert!(matches!(
        file_poll(&client.context, reset.clone()),
        Ok(FileCompletion::Pending)
    ));
    assert!(file_poll(&client.context, ticket).is_err());
    assert!(client.submit(new()).is_err());
    assert!(!b.exists());
    *release.0.lock().unwrap() = true;
    release.1.notify_all();
    assert!(matches!(client.finish(reset), Ok(FileCompletion::Reset)));
    assert_eq!(fs::read_to_string(&b).unwrap(), CONFIG);
    assert_eq!(document(&h.cache().snapshot()).target.as_ref(), Some(&b));
    assert!(client.submit(save()).is_err());
    assert!(matches!(client.call(new()), FileCompletion::Opened { .. }));
}

#[test]
fn abandoned_exit_review_and_unconsumed_grant_do_not_trap_the_session() {
    let folder = Folder::new();
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    client.call(new());
    let lost = client.context.request_exit().unwrap();
    client.reset();
    assert!(file_poll(&client.context, lost).is_err());
    let review = || {
        let FileCompletion::ExitReview {
            decision,
            protected,
        } = client
            .finish(client.context.request_exit().unwrap())
            .unwrap()
        else {
            panic!("exit prompt")
        };
        assert_eq!(protected.len(), 1);
        decision
    };
    let old = review();
    assert!(client.submit(new()).is_err());
    client.reset();
    assert!(
        client
            .submit(FileCommand::Resolve {
                decision: old,
                answer: FileAnswerDto::DiscardExit
            })
            .is_err()
    );
    assert!(matches!(
        client.resolve(review(), FileAnswerDto::Cancel),
        FileCompletion::Cancelled
    ));
    assert!(matches!(
        client.resolve(review(), FileAnswerDto::DiscardExit),
        FileCompletion::ExitGranted
    ));
    client.reset();
    assert!(!client.context.take_exit_grant());
    assert!(matches!(
        client.resolve(review(), FileAnswerDto::DiscardExit),
        FileCompletion::ExitGranted
    ));
    assert!(client.context.take_exit_grant());
    assert!(!client.context.take_exit_grant());
    assert!(file_reset(&client.context).is_err());
    assert!(client.submit(new()).is_err());
}

#[test]
fn dropping_the_last_client_clears_a_delivered_exit_prompt() {
    let folder = Folder::new();
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    client.call(new());
    let prompt = client
        .finish(client.context.request_exit().unwrap())
        .unwrap();
    assert!(matches!(prompt, FileCompletion::ExitReview { .. }));
    drop(client);
    let next = Client::new(&h);
    next.reset();
    assert!(matches!(next.call(new()), FileCompletion::Opened { .. }));
    assert_eq!(h.cache().snapshot().projection.documents.len(), 2);
}

#[test]
fn purpose_mismatch_and_old_validation_cannot_write_to_a_different_path() {
    let folder = Folder::new();
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    client.call(FileCommand::Paste {
        name: "pasted".into(),
        text: "kind: Config\ncurrent-context: dangling\n".into(),
    });
    let subject = subject(&h.cache().snapshot());
    let b = folder.path("b");
    let c = folder.path("c");
    let selection = client
        .context
        .select(
            FileSelectionPurpose::SaveAs {
                subject: subject.clone(),
            },
            vec![b.clone()],
        )
        .unwrap()
        .handle;
    assert!(
        client
            .submit(FileCommand::Export {
                subject: subject.clone(),
                selection: selection.clone()
            })
            .is_err()
    );
    let FileCompletion::Validation {
        decision: old,
        export: false,
        ..
    } = client.call(FileCommand::SaveAs {
        subject: subject.clone(),
        selection,
    })
    else {
        panic!("save validation")
    };
    let selection = client
        .context
        .select(
            FileSelectionPurpose::Export {
                subject: subject.clone(),
            },
            vec![c.clone()],
        )
        .unwrap()
        .handle;
    assert!(
        client
            .submit(FileCommand::Resolve {
                decision: old.clone(),
                answer: FileAnswerDto::Acknowledge
            })
            .is_err()
    );
    let FileCompletion::Validation {
        decision,
        export: true,
        ..
    } = client.call(FileCommand::Export { subject, selection })
    else {
        panic!("export validation")
    };
    assert!(
        client
            .submit(FileCommand::Resolve {
                decision: old,
                answer: FileAnswerDto::Acknowledge
            })
            .is_err()
    );
    assert!(
        matches!(client.resolve(decision, FileAnswerDto::Acknowledge),
            FileCompletion::Exported { path, .. } if Some(path.as_str()) == c.to_str())
    );
    assert!(!b.exists());
    assert!(c.exists());
    assert!(document(&h.cache().snapshot()).target.is_none());
}

#[test]
fn replacing_a_native_selection_revokes_comparison_and_export_before_the_next_command() {
    for export in [false, true] {
        let folder = Folder::new();
        let h = Harness::new(local(&folder), false, |_| false);
        let client = Client::new(&h);
        let text = if export {
            "kind: Config\ncurrent-context: dangling\n"
        } else {
            CONFIG
        };
        client.call(FileCommand::Paste {
            name: "pasted".into(),
            text: text.into(),
        });
        let subject = subject(&h.cache().snapshot());
        let previous = folder.path("previous");
        let next = folder.path("next");
        let before = CONFIG.replace("reader", "other");
        let purpose = if export {
            FileSelectionPurpose::Export {
                subject: subject.clone(),
            }
        } else {
            fs::write(&previous, &before).unwrap();
            FileSelectionPurpose::SaveAs {
                subject: subject.clone(),
            }
        };
        let selection = client
            .context
            .select(purpose.clone(), vec![previous.clone()])
            .unwrap()
            .handle;
        let (decision, answer) = if export {
            let FileCompletion::Validation {
                decision,
                export: true,
                ..
            } = client.call(FileCommand::Export { subject, selection })
            else {
                panic!("export validation")
            };
            (decision, FileAnswerDto::Acknowledge)
        } else {
            let FileCompletion::Comparison { decision, .. } =
                client.call(FileCommand::SaveAs { subject, selection })
            else {
                panic!("comparison")
            };
            (decision, FileAnswerDto::Replace)
        };
        client.context.select(purpose, vec![next.clone()]).unwrap();
        assert!(
            client
                .submit(FileCommand::Resolve { decision, answer })
                .is_err()
        );
        assert!(!next.exists());
        if export {
            assert!(!previous.exists());
        } else {
            assert_eq!(fs::read_to_string(previous).unwrap(), before);
        }
        assert!(document(&h.cache().snapshot()).target.is_none());
    }
}

#[test]
fn cancelled_picker_and_cancelled_exit_leave_the_current_confirmation_valid() {
    let folder = Folder::new();
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    client.call(FileCommand::Paste {
        name: "pasted".into(),
        text: CONFIG.into(),
    });
    let subject = subject(&h.cache().snapshot());
    let path = folder.write("previous", CONFIG.replace("reader", "other"));
    let purpose = FileSelectionPurpose::SaveAs {
        subject: subject.clone(),
    };
    let selection = client
        .context
        .select(purpose.clone(), vec![path.clone()])
        .unwrap()
        .handle;
    let FileCompletion::Comparison { decision, .. } =
        client.call(FileCommand::SaveAs { subject, selection })
    else {
        panic!("comparison")
    };
    assert!(client.context.select(purpose.clone(), vec![]).is_err());
    let FileCompletion::ExitReview { decision: exit, .. } = client
        .finish(client.context.request_exit().unwrap())
        .unwrap()
    else {
        panic!("exit")
    };
    assert!(
        client
            .context
            .select(purpose, vec![folder.path("other")])
            .is_err()
    );
    assert!(matches!(
        client.resolve(exit, FileAnswerDto::Cancel),
        FileCompletion::Cancelled
    ));
    assert!(matches!(
        client.resolve(decision, FileAnswerDto::Replace),
        FileCompletion::Saved { .. }
    ));
    assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
}

#[test]
fn replacing_a_preview_or_copy_validation_revokes_the_previous_review() {
    let folder = Folder::new();
    let source = folder.write("input", "kind: Config\ncurrent-context: dangling\n");
    let other = folder.write("other", CONFIG);
    let output = folder.path("copies");
    fs::create_dir(&output).unwrap();
    let h = Harness::new(local(&folder), false, |_| false);
    let client = Client::new(&h);
    let FileCompletion::Preview { review: stale, .. } = client.preview(other.clone()) else {
        panic!("preview")
    };
    let FileCompletion::Preview { review, .. } = client.preview(source) else {
        panic!("preview")
    };
    assert!(
        client
            .submit(FileCommand::Original { review: stale })
            .is_err()
    );
    let selected = client
        .context
        .select(
            FileSelectionPurpose::CopyFolder {
                review: review.clone(),
            },
            vec![output.clone()],
        )
        .unwrap();
    let FileCompletion::Copies { plan, .. } = client.call(FileCommand::PlanCopies {
        review: review.clone(),
        folder: selected.handle,
        names: vec![None],
    }) else {
        panic!("plan")
    };
    let FileCompletion::CopyValidation { decision, .. } =
        client.call(FileCommand::Copy { review, plan })
    else {
        panic!("copy validation")
    };
    let selection = client
        .context
        .select(FileSelectionPurpose::OpenFiles {}, vec![other])
        .unwrap();
    assert!(
        client
            .submit(FileCommand::Resolve {
                decision,
                answer: FileAnswerDto::Acknowledge
            })
            .is_err()
    );
    assert!(matches!(
        client.call(FileCommand::Preview {
            selection: selection.handle
        }),
        FileCompletion::Preview { .. }
    ));
    assert!(h.cache().snapshot().projection.documents.is_empty());
    assert!(!output.join("input").exists());
}

#[test]
fn cluster_editor_change_invalidates_local_approval_and_respects_exit_gate() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", CONFIG);
    let destination = folder.write("copy", CONFIG.replace("reader", "other"));
    let h = Harness::new(local(&folder), false, |point| point == Checkpoint::Turn);
    let client = Client::new(&h);
    let ctx = ClusterContext::local(&client.context);
    let original = subject(&h.cache().snapshot());
    let selection = client
        .context
        .select(
            FileSelectionPurpose::SaveAs {
                subject: original.clone(),
            },
            vec![destination.clone()],
        )
        .unwrap();
    let FileCompletion::Comparison { decision, .. } = client.call(FileCommand::SaveAs {
        subject: original.clone(),
        selection: selection.handle,
    }) else {
        panic!("expected comparison")
    };
    let create = ClusterApplyArgs {
        subject: original,
        target: ClusterTargetDto::New {},
        draft: ClusterDraftDto {
            name: ClusterChange::Set {
                value: "added".into(),
            },
            server: ClusterChange::Set {
                value: "https://test.invalid".into(),
            },
            ..Default::default()
        },
        confirmation: None,
    };
    let ClusterApplyDto::Applied {
        entry,
        changed: true,
    } = cluster_apply(&ctx, create).unwrap().wait().unwrap()
    else {
        panic!()
    };
    assert!(
        client
            .submit(FileCommand::Resolve {
                decision,
                answer: FileAnswerDto::Replace
            })
            .and_then(|ticket| client.finish(ticket))
            .is_err()
    );
    let current = subject(&h.cache().snapshot());
    let detail = cluster_detail(
        &ctx,
        ClusterDetailArgs {
            subject: current.clone(),
            entry,
        },
    )
    .unwrap()
    .wait()
    .unwrap();
    assert_eq!(
        detail.name,
        ClusterValue::Present {
            value: "added".into()
        }
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    assert_eq!(
        fs::read_to_string(&destination).unwrap(),
        CONFIG.replace("reader", "other")
    );
    h.gate.armed.store(true, Ordering::Release);
    h.gate.wait();
    let request = ClusterHistoryArgs { subject: current };
    let undo = cluster_undo(&ctx, request.clone()).unwrap();
    let ticket = client.context.request_exit().unwrap();
    assert!(cluster_redo(&ctx, request).is_err());
    h.gate.release();
    let undone = undo.wait().unwrap();
    assert!(undone.changed && undone.can_redo);
    assert!(matches!(
        client.finish(ticket),
        Ok(FileCompletion::ExitGranted)
    ));
    assert!(
        cluster_redo(
            &ctx,
            ClusterHistoryArgs {
                subject: undone.subject
            }
        )
        .is_err()
    );
    assert!(client.context.take_exit_grant());
    assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
}
