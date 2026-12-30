[English](README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Docker

The image runs the embedded web server for Linux amd64 and arm64. **The server uses one shared password when configured.** Keep Docker publishing on loopback for passwordless local work. A wildcard or non-loopback bind requires a password before the listener opens. Use fictional data for this example.

## Verify the image

Follow the [installation guide](install.md) to set the trust inputs for your publisher and tag. Install crane 0.22.1 and `jq` as well. Use `ghcr.io/mihalych-pro/kubesmith` for GitHub. For GitLab replace that value with the project's Container Registry path without a tag.

From an independent trusted source, set `INDEX_DIGEST` to the full OCI index digest including `sha256:` and `SOURCE_COMMIT` to the full Git commit ID for the release. If the registry requires authentication, sign in with read access.

```sh
export REPOSITORY=ghcr.io/mihalych-pro/kubesmith
(
  set -e
  index="$REPOSITORY@${INDEX_DIGEST:?}"
  manifest=$(crane manifest "$index")
  printf '%s\n' "$manifest" | jq --exit-status '
    (.manifests | map(.platform.os + "/" + .platform.architecture) | sort) == ["linux/amd64", "linux/arm64"]
    and (.manifests | map(.digest) | unique | length) == 2'
  for digest in "$INDEX_DIGEST" $(printf '%s\n' "$manifest" | jq -r '.manifests[].digest'); do
    cosign verify --certificate-identity "${WORKFLOW:?}@refs/tags/${TAG:?}" \
      --certificate-oidc-issuer "${ISSUER:?}" --trusted-root="${TRUSTED_ROOT:-}" \
      --annotations "version=${TAG#v}" --annotations "revision=${SOURCE_COMMIT:?}" \
      "$REPOSITORY@$digest"
  done
)
```

Cosign verifies the signed index and both platform manifests against the expected version, revision and publisher. Stop on any failure. Use the same digest to run the image.

## Start on loopback

The first run needs no host folder. Docker publishes only on the local IPv4 loopback address.

```sh
docker run --rm --env KUBESMITH_WEB_PASSWORD=choose-a-local-password -p 127.0.0.1:8820:8820 "$REPOSITORY@$INDEX_DIGEST"
```

Open [the workspace](http://127.0.0.1:8820/) and check [health](http://127.0.0.1:8820/healthz) for `ok`. Send the same password with HTTP Basic authentication, for example `curl --user kubesmith:choose-a-local-password http://127.0.0.1:8820/healthz`. The process runs as `65532:65532` and listens on `0.0.0.0:8820` inside the container. Stop it with Ctrl+C. Removing this container discards memory and any files written in its writable layer.

If you need a catalog, mount only a dedicated directory readable by that user at `/home/nonroot/.kube`. Even a read-only mount allows downloads. Read [web mode](web-mode.md) before sharing files.

## Kubeconfig permissions

The default image user is `65532:65532`. On a native Linux bind mount, a host kubeconfig with mode `0600` belongs to the host UID, so the default container user cannot read it. Docker Desktop on macOS may map the mount through its VM. The checked arm64 image opened the fictional mode-0600 file with the default UID. Use a dedicated read-only mount outside `/home/nonroot` with your host UID and GID for deterministic behavior across Docker engines.

```sh
docker run --rm --user "$(id -u):$(id -g)" --env HOME=/tmp --env KUBESMITH_WEB_PASSWORD=choose-a-local-password \
  --volume "$HOME/.kube:/config:ro" \
  -p 127.0.0.1:8820:8820 "$REPOSITORY@$INDEX_DIGEST" \
  --web --dir /config
```

This keeps the host file at mode `0600` and lets the server catalog open it. Docker Desktop may show no container user name for a numeric host UID, which is safe. Do not loosen kubeconfig permissions only to make the default UID work.
