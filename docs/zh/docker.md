[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](README.md)

# Docker

镜像在 Linux amd64 和 arm64 上运行内置网页服务器。**服务器配置后使用一个共享密码。** 如需无密码本地工作，请只在 loopback 地址发布 Docker。监听 wildcard 或非本机地址时，必须先配置密码。请在本示例中使用虚构数据。

## 验证镜像

按照[安装指南](install.md)为发布平台和标签设置信任参数。另需安装 crane 0.22.1 和 `jq`。GitHub 使用 `ghcr.io/mihalych-pro/kubesmith`。GitLab 用户请将其替换为项目 Container Registry 中不含标签的路径。

从独立的可信来源取得完整 OCI 索引摘要（包含 `sha256:`）和发布版本的完整 Git 提交 ID，分别赋给 `INDEX_DIGEST` 和 `SOURCE_COMMIT`。如果镜像仓库要求身份验证，请使用有读取权限的账号登录。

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

Cosign 按预期版本、提交和发布者验证索引与两个平台清单的签名。任何检查失败时请停止。启动镜像时使用同一个摘要。

## 在本机启动

首次运行无需挂载主机目录。Docker 只在本机 IPv4 回环地址上发布端口。

```sh
docker run --rm --env KUBESMITH_WEB_PASSWORD=choose-a-local-password -p 127.0.0.1:8820:8820 "$REPOSITORY@$INDEX_DIGEST"
```

打开[工作区](http://127.0.0.1:8820/)，确认[健康检查](http://127.0.0.1:8820/healthz)返回 `ok`。通过 HTTP Basic 发送同一个密码，例如 `curl --user kubesmith:choose-a-local-password http://127.0.0.1:8820/healthz`。容器内的进程以 `65532:65532` 身份运行，监听 `0.0.0.0:8820`。按 Ctrl+C 停止。删除容器后，内存中的数据和写入容器可写层的文件都会丢失。

如需使用文件目录，请仅将该用户可读的专用目录挂载至 `/home/nonroot/.kube`。即使以只读方式挂载，其他人也能下载文件。共享前请阅读[网页模式](web-mode.md)。

## kubeconfig 权限

镜像的默认用户是 `65532:65532`。在原生 Linux bind mount 中，主机上权限为 `0600` 的 kubeconfig 属于主机 UID，因此默认容器用户无法读取它。macOS Docker Desktop 可能通过虚拟机映射挂载。经过检查的 arm64 镜像使用默认 UID 也能打开这个虚构的 `0600` 文件。为了在不同 Docker 引擎中保持确定行为，请在 `/home/nonroot` 之外使用专用的只读挂载，并使用主机 UID 和 GID 启动容器。

```sh
docker run --rm --user "$(id -u):$(id -g)" --env HOME=/tmp --env KUBESMITH_WEB_PASSWORD=choose-a-local-password \
  --volume "$HOME/.kube:/config:ro" \
  -p 127.0.0.1:8820:8820 "$REPOSITORY@$INDEX_DIGEST" \
  --web --dir /config
```

主机文件仍保持 `0600` 权限，服务器可以打开它。Docker Desktop 可能不会为数字 UID 显示用户名，这不影响安全性。不要为了使用默认 UID 而降低 kubeconfig 的权限。
