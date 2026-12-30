[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](README.md)

# 安装 Kubesmith

日常使用请选择稳定发布标签，测试时请选择预发布标签。打开 [GitHub Releases](https://github.com/mihalych-pro/kubesmith/releases) 或 GitLab 项目的 Releases 页面。请从同一发布平台下载同一标签下的所有文件。如果尚未发布，请按下文说明从源码构建。

| 系统 | 终端和网页 | 桌面 |
| --- | --- | --- |
| Linux amd64 | `kubesmith-tui-linux-amd64.tar.gz` | `kubesmith-gui-linux-amd64.tar.gz` |
| Linux arm64 | `kubesmith-tui-linux-arm64.tar.gz` | `kubesmith-gui-linux-arm64.tar.gz` |
| macOS amd64 | `kubesmith-tui-macos-amd64.tar.gz` | `kubesmith-gui-macos-amd64.dmg` |
| macOS arm64 | `kubesmith-tui-macos-arm64.tar.gz` | `kubesmith-gui-macos-arm64.dmg` |
| Windows amd64 | `kubesmith-tui-windows-amd64.zip` | `kubesmith-gui-windows-amd64.zip` |
| Windows arm64 | `kubesmith-tui-windows-arm64.zip` | `kubesmith-gui-windows-arm64.zip` |

Intel 或 AMD x86-64 请选择 `amd64`，Apple 芯片和其他 64 位 ARM 系统请选择 `arm64`。终端程序内置网页服务器，桌面应用单独启动。

## 打开前验证

请使用 POSIX shell、Cosign 3.1.7 和 `sha256sum`。SHA-256 用于核对文件内容，[Cosign](https://docs.sigstore.dev/cosign/verifying/verify/) 用于验证签名者身份。请通过独立于下载文件的渠道确认标签、工作流和签发者。

**GitHub。** 将示例标签替换为所选版本的完整标签，保留开头的 `v`。

```sh
export TAG="<release-tag>"
export WORKFLOW=https://github.com/mihalych-pro/kubesmith/.github/workflows/tag.yml
export ISSUER=https://token.actions.githubusercontent.com
unset TRUSTED_ROOT
```

**GitLab。** 将 `TAG` 设为所选标签，`ISSUER` 设为已确认的 GitLab 服务器地址，`WORKFLOW` 设为项目地址加上 `//.gitlab-ci.yml`（保留两个斜杠）。将 `TRUSTED_ROOT` 设为管理员另行提供的 Sigstore 信任根 JSON 文件的绝对路径。

将 `F`、`F.sha256`、`F.sigstore.json` 和 `F.sha256.sigstore.json` 保存到同一文件夹。在该文件夹中打开终端。将 `FILE` 设为表中对应的软件包全名。

```sh
FILE=kubesmith-tui-linux-amd64.tar.gz
(
  for item in "$FILE" "$FILE.sha256"; do
    cosign verify-blob --bundle "$item.sigstore.json" \
      --certificate-identity "${WORKFLOW:?}@refs/tags/${TAG:?}" \
      --certificate-oidc-issuer "${ISSUER:?}" --trusted-root="${TRUSTED_ROOT:-}" \
      "$item" || exit 1
  done
  sha256sum --check "$FILE.sha256"
)
```

确认 `sha256sum` 为所选文件输出 `OK`。**如果缺少文件或任何检查失败，请立即停止。** 如需验证全部 50 个文件，请参阅[验证完整版本](../../CONTRIBUTING.md#release-verification)。

容器用户请参阅 [Docker 指南](docker.md)。

## 打开应用

解压 tar.gz 或 ZIP，将可执行文件放入 `PATH` 中的目录。运行 `kubesmith` 启动终端程序，运行 `kubesmith-gui` 启动桌面应用（Windows 下加 `.exe`）。在 macOS 上打开验证过的 DMG，将 `Kubesmith.app` 拖到同一窗口中的“应用程序”文件夹快捷方式上。

Linux 终端程序采用静态链接。桌面应用需要 Linux 上的 glibc 2.43 和 WebKitGTK 4.1、macOS 11 或更高版本，或安装了 WebView2 的 Windows 10 1803 及以上版本（包括 Windows 11）。接下来请参阅[首次使用](README.md)。

## 从源码构建

安装[开发工具](../../CONTRIBUTING.md)，在仓库根目录执行以下命令。

```sh
task gui-install
task gui-build
task build
```

运行 `./target/debug/kubesmith`，或用 `task gui-dev` 启动桌面应用。本地发布构建的产物位于 `dist/<platform>/<architecture>/`。其校验和无法证明发布者身份。
