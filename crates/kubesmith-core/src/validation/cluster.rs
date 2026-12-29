//! The rules of one cluster (client-go `validation.go` `validateClusterInfo`, lines 227-261,
//! `transport/transport.go` lines 84-85 and the URL rules of `rest/url_utils.go` and `helpers.go`).

use super::data;
use super::document::extension_duplicates;
use super::files::{self, Check};
use super::url::{self, ServerProblem};
use super::{Code, Diagnostic, Options, is_set, name_of, set_fields};
use crate::model::{Cluster, NamedCluster};
use crate::yaml::YamlPath;

/// Return the diagnostics of the cluster `item` at `index`.
pub(super) fn diagnostics(index: usize, item: &NamedCluster, options: &Options) -> Vec<Diagnostic> {
    let at = YamlPath::root().key("clusters").index(index).key("cluster");
    let name = name_of(&item.name);
    let default = Cluster::default();
    let cluster = item.cluster.as_ref().unwrap_or(&default);
    let mut found = extension_duplicates(&at.clone().key("extensions"), &cluster.extensions);

    let server_path = at.clone().key("server");
    match cluster
        .server
        .as_deref()
        .filter(|server| !server.is_empty())
    {
        None => found
            .push(Diagnostic::new(Code::ClusterServerMissing, server_path).arg("cluster", name)),
        Some(server) => match url::server_problem(server) {
            None => {}
            Some(ServerProblem::Invalid) => {
                found.push(
                    Diagnostic::new(Code::ClusterServerInvalid, server_path).arg("cluster", name),
                );
            }
            Some(ServerProblem::SchemeUnsupported(scheme)) => found.push(
                Diagnostic::new(Code::ClusterServerSchemeUnsupported, server_path)
                    .arg("cluster", name)
                    .arg("scheme", scheme),
            ),
        },
    }
    if let Some(proxy) = cluster
        .proxy_url
        .as_deref()
        .filter(|proxy| !proxy.is_empty())
        && !url::is_valid_proxy(proxy)
    {
        found.push(
            Diagnostic::new(Code::ClusterProxyUrlInvalid, at.clone().key("proxy-url"))
                .arg("cluster", name),
        );
    }
    let ca_fields = set_fields(
        &at,
        &[
            (
                "certificate-authority",
                is_set(&cluster.certificate_authority),
            ),
            (
                "certificate-authority-data",
                is_set(&cluster.certificate_authority_data),
            ),
        ],
    );
    if let [file, data] = ca_fields.as_slice() {
        found.push(
            Diagnostic::new(Code::ClusterCaFileAndData, data.clone())
                .related(file.clone())
                .arg("cluster", name),
        );
    }
    if cluster.insecure_skip_tls_verify == Some(true) {
        let insecure = at.clone().key("insecure-skip-tls-verify");
        let diagnostic = if ca_fields.is_empty() {
            Diagnostic::new(Code::TlsInsecure, insecure)
        } else {
            Diagnostic::new(Code::TlsInsecureWithCa, insecure).related_all(ca_fields)
        };
        found.push(diagnostic.arg("cluster", name));
    }
    found.extend(data::cluster(&at, cluster, options.now));
    found.extend(files::unreadable(
        &options.files,
        &at,
        "certificate-authority",
        cluster.certificate_authority.as_deref(),
        Check::Opens,
    ));
    found
}
