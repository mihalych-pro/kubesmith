import type { ClusterDetailDto } from "@bindings/ClusterDetailDto";
import type { EntryIdDto } from "@bindings/EntryIdDto";

export function detail(entry: EntryIdDto, name = "dev"): ClusterDetailDto {
  return {
    entry,
    name: { kind: "present", value: name },
    server: { kind: "present", value: "https://api.dev.example.com:6443" },
    tlsServerName: { kind: "absent" },
    insecureSkipTlsVerify: { kind: "absent" },
    certificateAuthority: { kind: "absent" },
    certificateAuthorityData: { kind: "absent" },
    proxyUrl: { kind: "absent" },
    disableCompression: { kind: "present", value: false },
    serverQueryOrFragment: false,
    proxyQueryOrFragment: false,
    contexts: ["dev", "dev-oidc"],
    ambiguous: false,
    extensions: ["project"],
    extraKeys: ["custom"],
    diagnostics: [],
  };
}
