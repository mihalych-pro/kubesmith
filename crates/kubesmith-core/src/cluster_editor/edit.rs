//! Translate a typed draft into a single history group. Never apply the group here.

use super::{Bundle, Field, Problem, Reason, detail::protected, existing};
use crate::inspect::secrets;
use crate::model::{Cluster, EntryKind, EntryRef, Kubeconfig, NamedCluster, Operation};
use crate::validation;
use crate::yaml::{NodeKind, PathSegment, Scalar, YamlDocument, YamlPath};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    New,
    Existing(usize),
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Change<T> {
    #[default]
    Keep,
    Set(T),
    Remove,
}

impl<T> fmt::Debug for Change<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Keep => "Keep",
            Self::Set(_) => "Set(..)",
            Self::Remove => "Remove",
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Draft {
    pub name: Change<String>,
    pub server: Change<String>,
    pub tls_server_name: Change<String>,
    pub insecure_skip_tls_verify: Change<bool>,
    pub certificate_authority: Change<String>,
    pub certificate_authority_data: Change<Bundle>,
    pub proxy_url: Change<String>,
    pub disable_compression: Change<bool>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Plan {
    pub index: usize,
    pub operations: Vec<Operation>,
    /// Require review of these losses before applying the group.
    pub effects: Vec<Field>,
}

impl fmt::Debug for Plan {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Plan")
            .field("index", &self.index)
            .field("effects", &self.effects)
            .finish_non_exhaustive()
    }
}

/// Check the draft against the current entry. The workspace validates the whole candidate.
pub fn plan(
    model: &Kubeconfig,
    target: Target,
    draft: &Draft,
    browser: bool,
) -> Result<Plan, Problem> {
    let unavailable = Field::Cluster.problem(Reason::Unavailable);
    let count = model.names().clusters.count().ok_or(unavailable)?;
    let empty = NamedCluster::default();
    let (index, item) = match target {
        Target::New => (count, &empty),
        Target::Existing(index) => (index, existing(model, index)?),
    };
    let default = Cluster::default();
    let cluster = item.cluster.as_ref().unwrap_or(&default);
    let mut group = Plan {
        index,
        operations: Vec::new(),
        effects: Vec::new(),
    };
    group.name(model, target, item, &draft.name)?;
    if matches!(draft.server, Change::Remove)
        || target == Target::New && matches!(draft.server, Change::Keep)
    {
        return Err(Field::Server.problem(Reason::Required));
    }
    for (field, change, original) in [
        (Field::Server, &draft.server, &cluster.server),
        (
            Field::TlsServerName,
            &draft.tls_server_name,
            &cluster.tls_server_name,
        ),
        (Field::ProxyUrl, &draft.proxy_url, &cluster.proxy_url),
    ] {
        let action = text_change(field, change, original.as_deref())?;
        let review = original
            .as_deref()
            .is_some_and(|s| protected(field, s, browser));
        group.field(model.document(), field, action, review)?;
    }
    group.authority(model, cluster, draft, browser)?;
    let compression = boolean_change(draft.disable_compression, cluster.disable_compression);
    group.field(
        model.document(),
        Field::DisableCompression,
        compression,
        false,
    )?;
    Ok(group)
}

impl Plan {
    fn entry(&self) -> EntryRef {
        EntryRef {
            kind: EntryKind::Cluster,
            index: self.index,
        }
    }

    fn name(
        &mut self,
        model: &Kubeconfig,
        target: Target,
        item: &NamedCluster,
        change: &Change<String>,
    ) -> Result<(), Problem> {
        let name = match change {
            Change::Keep if target != Target::New => return Ok(()),
            Change::Set(name) if item.name.as_ref() == Some(name) => return Ok(()),
            Change::Set(name) if !name.trim().is_empty() => name,
            _ => return Err(Field::Name.problem(Reason::Required)),
        };
        if name.contains(char::is_control) {
            return Err(Field::Name.problem(Reason::Invalid));
        }
        if model
            .view()
            .clusters
            .iter()
            .flatten()
            .any(|other| other.name.as_ref() == Some(name))
        {
            return Err(Field::Name.problem(Reason::Duplicate));
        }
        let document = model.document();
        let operation = if target == Target::New {
            let path = YamlPath::root().key("clusters");
            if document.has_referenced_anchor(&path)
                || document.is_alias_or_tagged(&path)
                || model.view().clusters.is_some()
                    && document.node_kind(&path) != Some(NodeKind::Sequence)
            {
                return Err(Field::Cluster.problem(Reason::Unavailable));
            }
            Operation::AddEntry {
                kind: EntryKind::Cluster,
                name: name.clone(),
            }
        } else {
            let entry = self.entry();
            check_scalar(document, Field::Name, &Field::Name.path(self.index))?;
            if item.name.as_deref().is_some_and(|s| !s.is_empty()) {
                for reference in model
                    .dangling_references(entry)
                    .map_err(|_| Field::Name.problem(Reason::Unavailable))?
                {
                    check_scalar(document, Field::Name, &reference)?;
                }
            }
            Operation::RenameEntry {
                entry,
                to: name.clone(),
            }
        };
        self.operations.push(operation);
        Ok(())
    }

    fn authority(
        &mut self,
        model: &Kubeconfig,
        cluster: &Cluster,
        draft: &Draft,
        browser: bool,
    ) -> Result<(), Problem> {
        use Field::{
            CertificateAuthority as File, CertificateAuthorityData as Data,
            InsecureSkipTlsVerify as Skip,
        };
        // Check simultaneous requests before dropping identical values.
        let set_file = matches!(draft.certificate_authority, Change::Set(_));
        let set_data = matches!(draft.certificate_authority_data, Change::Set(_));
        if set_file && set_data {
            return Err(Data.problem(Reason::Conflict));
        }
        if draft.insecure_skip_tls_verify == Change::Set(true) && (set_file || set_data) {
            return Err(Skip.problem(Reason::Conflict));
        }
        let document = model.document();
        let original_file = cluster.certificate_authority.as_deref();
        let original_data = cluster.certificate_authority_data.as_deref();
        let original_skip = cluster.insecure_skip_tls_verify == Some(true);
        let mut file = text_change(File, &draft.certificate_authority, original_file)?;
        let mut data = match &draft.certificate_authority_data {
            Change::Set(bundle) => {
                let encoded = bundle.encode()?;
                if original_data.is_some_and(|s| {
                    s.bytes()
                        .filter(|b| !matches!(b, b'\r' | b'\n'))
                        .eq(encoded.bytes())
                }) {
                    Change::Keep
                } else {
                    Change::Set(Scalar::String(encoded))
                }
            }
            Change::Remove => Change::Remove,
            Change::Keep => Change::Keep,
        };
        let mut skip = boolean_change(
            draft.insecure_skip_tls_verify,
            cluster.insecure_skip_tls_verify,
        );
        let enable_skip = matches!(skip, Change::Set(Scalar::Bool(true)));
        let give_file = matches!(file, Change::Set(_));
        let give_data = matches!(data, Change::Set(_));
        // The typed view omits both nulls and values of the wrong type.
        let malformed = |field: Field| {
            let path = field.path(self.index);
            model.problems().iter().any(|problem| problem.path == path)
        };
        let had_file = original_file.is_some_and(|s| !s.is_empty()) || malformed(File);
        let had_data = original_data.is_some_and(|s| !s.is_empty()) || malformed(Data);
        if (give_file || give_data) && original_skip && skip == Change::Keep {
            skip = Change::Set(Scalar::Bool(false));
        }
        if (enable_skip || give_data) && had_file {
            file = Change::Remove;
        }
        if (enable_skip || give_file) && had_data {
            data = Change::Remove;
        }
        let lose_skip = original_skip && (had_file || had_data || give_file || give_data);
        let lose_file = had_file
            && (enable_skip
                || give_data
                || original_skip
                || had_data
                || original_file.is_none_or(|s| protected(File, s, browser)));
        self.field(document, Skip, skip, lose_skip)?;
        self.field(document, File, file, lose_file)?;
        self.field(document, Data, data, had_data)
    }

    fn field(
        &mut self,
        document: &YamlDocument,
        field: Field,
        change: Change<Scalar>,
        review: bool,
    ) -> Result<(), Problem> {
        if change == Change::Keep {
            return Ok(());
        }
        let path = field.path(self.index);
        check_scalar(document, field, &path)?;
        let entry = self.entry();
        let relative = YamlPath::root().key(field.key());
        let operation = match change {
            Change::Set(value) => Operation::SetField {
                entry,
                field: relative,
                value,
            },
            Change::Remove if document.node_kind(&path).is_some() => Operation::RemoveField {
                entry,
                field: relative,
            },
            _ => return Ok(()),
        };
        if review {
            self.effects.push(field);
        }
        self.operations.push(operation);
        Ok(())
    }
}

fn boolean_change(change: Change<bool>, original: Option<bool>) -> Change<Scalar> {
    match change {
        Change::Set(value) if original != Some(value) => Change::Set(Scalar::Bool(value)),
        Change::Remove => Change::Remove,
        _ => Change::Keep,
    }
}

fn text_change(
    field: Field,
    change: &Change<String>,
    original: Option<&str>,
) -> Result<Change<Scalar>, Problem> {
    let text = match change {
        Change::Set(text) if original != Some(text) => text,
        Change::Remove => return Ok(Change::Remove),
        _ => return Ok(Change::Keep),
    };
    if text.trim().is_empty() {
        return Err(field.problem(Reason::Required));
    }
    let valid = match field {
        Field::Server | Field::ProxyUrl => {
            validation::editor_url(text, field == Field::ProxyUrl) && !secrets::is_placeholder(text)
        }
        Field::TlsServerName => {
            !text.contains(char::is_whitespace) && !text.contains(['/', '@', '?', '#'])
        }
        _ => true,
    };
    if !valid
        || text.contains(char::is_control)
        || matches!(text.as_str(), "<masked>" | "<redacted>")
    {
        return Err(field.problem(Reason::Invalid));
    }
    Ok(Change::Set(Scalar::String(text.clone())))
}

// A referenced anchor can change another entry outside the plan.
fn check_scalar(document: &YamlDocument, field: Field, path: &YamlPath) -> Result<(), Problem> {
    let mut parent = YamlPath::root();
    for segment in path.segments() {
        parent = match segment {
            PathSegment::Key(key) => parent.key(key),
            PathSegment::Index(index) => parent.index(*index),
        };
        if document.has_referenced_anchor(&parent)
            || document.is_alias_or_tagged(&parent)
            || document
                .keys(&parent)
                .is_some_and(|keys| keys.iter().any(|key| key == "<<"))
        {
            return Err(field.problem(Reason::Unavailable));
        }
    }
    if document
        .node_kind(path)
        .is_some_and(|kind| kind != NodeKind::Scalar)
    {
        return Err(field.problem(Reason::Unavailable));
    }
    Ok(())
}
