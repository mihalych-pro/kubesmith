[English](README.md) · [Русский](README.ru.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [简体中文](README.zh.md)

# <img src="gui/public/branding/kubesmith-icon.png" width="40" alt=""> kubesmith

Kubesmith 是一款 Kubernetes **kubeconfig 文件编辑器**。你可以同时打开多个文件，查看各个上下文使用的服务器和用户，修复失效的引用，还可以导出副本与团队成员共享。编辑时无需连接集群。

[在浏览器中打开编辑器](https://mihalych-pro.github.io/kubesmith/) · [下载最新版本](https://github.com/mihalych-pro/kubesmith/releases/latest) · [试用示例文件](docs/zh/README.md) · [安装](#安装)

## 选择运行模式

| 模式 | 适用场景 | 文件存放位置 |
| --- | --- | --- |
| [终端（TUI）](docs/zh/command-line.md) | 在命令行或通过 SSH 工作。 | 文件保留在运行 `kubesmith` 的计算机上。 |
| [桌面应用（GUI）](docs/zh/desktop-app.md) | 在窗口中使用表单和快捷键编辑本地文件。 | `kubesmith-gui` 直接打开文件，无需启动 Web 服务器。 |
| [Web 服务器](docs/zh/web-mode.md) · [Docker](docs/zh/docker.md) | 在多个浏览器之间共享工作区。 | 上传的文件保存在服务器内存中。用户也可以打开服务器上的文件，或将上传的文件保存到指定目录。 |
| [仅浏览器模式](docs/zh/browser-only.md) · [GitHub Pages](https://mihalych-pro.github.io/kubesmith/) | 在浏览器中独立工作，或通过 Docker 自行部署静态网站。 | 浏览器通过 WebAssembly 在本地处理文件。你可以在浏览器中保存加密快照。 |

## 编辑功能

所有标签页都只对**当前选中的文件**生效。要查看其他配置，请切换文件。应用更改后，文档会在内存中更新。保存文件或下载副本前，你可以撤销或重做更改。

- **服务器** — 修改 Kubernetes API 地址、TLS 设置、CA 证书和代理配置。
- **用户** — 配置令牌、客户端证书、基本身份验证和 `exec` 插件。你可以使用 AWS EKS、GKE、Azure、OIDC、Teleport、DigitalOcean 或 Deckhouse 的预设，也可以自定义命令。
- **上下文和关联** — 关联服务器与用户，设置命名空间和当前上下文，在重命名条目前查看引用关系。
- **YAML 和问题** — 直接编辑 YAML，定位语法错误，查看警告，并在有修复建议时应用相应的更改。
- **凭据** — 查看 JWT 的标头、声明和过期时间。查看时不会验证签名。每个 `exec` 参数和环境变量都可以单独设为**自动**、**机密**或**文本**。

**下载的副本默认包含机密信息。** 分享文件时，请选择移除已识别的机密信息，并在发送前检查副本。编辑器会保留原始值。

界面支持简体中文、英语、俄语、西班牙语和德语。你可以选择浅色或深色配色方案，跟随系统主题，或在 TUI 中使用终端调色板。

## 支持的平台

| 平台 | 架构 | 内置 Web 服务器和 MCP 的 TUI | 桌面应用 |
| --- | --- | --- | --- |
| Linux | amd64、arm64 | `.tar.gz` 包含静态链接的可执行文件 | `.tar.gz` · 需要 glibc 2.43 和 WebKitGTK 4.1 |
| macOS | Intel、Apple 芯片 | `.tar.gz` | `.dmg` 包含 Kubesmith.app · macOS 11 及以上版本 |
| Windows | amd64、arm64 | `.zip` | `.zip` · Windows 10 版本 1803 及以上版本，需安装 WebView2 |

两个 Docker 镜像均支持 `linux/amd64` 和 `linux/arm64`。如果 GitHub Container Registry（GHCR）要求身份验证，请使用有软件包读取权限的账号登录。

## 安装

可以安装终端编辑器（`kubesmith`）、桌面应用（`kubesmith-gui`）或同时安装两者。请运行所需软件包对应的命令。

[手动下载并验证发布包](docs/zh/install.md)。

### [Homebrew](https://github.com/mihalych-pro/homebrew-tap) · macOS 和 Linux

```sh
brew install mihalych-pro/tap/kubesmith
brew install --cask mihalych-pro/tap/kubesmith-gui
```

### [Scoop](https://github.com/mihalych-pro/scoop) · Windows

在 PowerShell 中添加软件包仓库。此步骤只需执行一次。

```powershell
scoop bucket add mihalych-pro https://github.com/mihalych-pro/scoop
```

然后安装其中一个或两个软件包。

```powershell
scoop install mihalych-pro/kubesmith
scoop install mihalych-pro/kubesmith-gui
```

## 在本地启动

在存放[示例文件 `demo.yaml`](docs/zh/README.md) 的目录中运行以下任一命令。

```sh
kubesmith --file demo.yaml
kubesmith-gui --file demo.yaml
```

如果列表中有多个文件，请选择 `demo.yaml`。在**服务器**标签页中打开 `studio`，即可查看 API 地址。在 TUI 中，使用方向键选择文件，按两次 Tab 键移至 `studio`，然后按 Enter 键。

如果在 macOS 上使用 DMG 安装，请将 Kubesmith.app 拖到“应用程序”文件夹。要从终端启动桌面应用，请使用 `/Applications/Kubesmith.app/Contents/MacOS/kubesmith-gui`。

TUI 和 GUI 共用设置和文件搜索规则。两者都会读取 `~/.kube`、已配置的来源、`KUBECONFIG` 以及通过 `--file` 或 `--dir` 指定的路径。使用 `--read-only` 可禁止写入 kubeconfig 文件。

## 运行共享 Web 服务器

运行 `kubesmith --web`，然后打开终端显示的地址，通常为 [http://127.0.0.1:8820](http://127.0.0.1:8820)。所有有权访问工作区的人都可以编辑共享文档和下载凭据。启动前请检查服务器账号的 `~/.kube` 和[已配置的目录](docs/zh/web-mode.md)。关闭标签页后，上传的文件仍保留在服务器上。

只有 `127.0.0.1` 和 `::1` 等回环地址允许免密码访问。使用 Docker 时，请先在终端中设置并导出环境变量 `KUBESMITH_WEB_PASSWORD`。服务器在容器内监听所有网络接口。以下示例仅向本机开放端口。

```sh
docker run --rm --publish 127.0.0.1:8820:8820 \
  --env KUBESMITH_WEB_PASSWORD ghcr.io/mihalych-pro/kubesmith:latest
```

使用用户名 `kubesmith` 和共享密码登录。目录挂载方法见 [Docker 指南](docs/zh/docker.md)，TLS 和反向代理配置示例见 [Web 模式指南](docs/zh/web-mode.md)。

## 仅在浏览器中运行编辑器

[GitHub Pages](https://mihalych-pro.github.io/kubesmith/) 提供最新稳定版。预发布版本不会更新该网站。要自行部署编辑器，请运行包含静态网站的 nginx 镜像，然后打开 [http://127.0.0.1:8080](http://127.0.0.1:8080)。

```sh
docker run --rm --publish 127.0.0.1:8080:8080 \
  ghcr.io/mihalych-pro/kubesmith:browser-only-latest
```

页面加载完成后即可离线工作。文件默认仅保存在内存中。关闭标签页前，请下载副本，或将已打开的文件和设置作为加密快照保存到 IndexedDB。恢复快照时，请使用相同的网站、浏览器配置文件和口令。详见[浏览器存储与本地构建](docs/zh/browser-only.md)。

在源码目录中运行 `task gui-browser-only-build`，将静态网站生成到 `dist/browser-only/`。运行 `task browser-only-docker-build` 可构建本地镜像 `kubesmith/browser-only:local`。

## 连接 MCP 客户端

使用 `kubesmith --mcp` 通过 stdio 连接，或使用 `kubesmith --mcp-listen 127.0.0.1:8821` 通过 Streamable HTTP 连接。添加 `--web` 即可与浏览器共享同一工作区。[MCP 工具](docs/zh/web-mode.md) 可以读取已隐藏机密信息的 YAML、显示选定的机密值以及编辑文档。请仅向可信客户端授予访问权限。

## 屏幕截图

| 终端 | 桌面应用 |
| --- | --- |
| ![终端编辑器](docs/zh/images/terminal.png) | ![桌面编辑器](docs/zh/images/desktop-app.png) |
| **共享 Web 工作区** | **仅浏览器模式下的下载选项** |
| ![Web 工作区](docs/zh/images/web-ui.png) | ![下载时保留或移除机密信息](docs/zh/images/browser-download.png) |

[参与贡献](CONTRIBUTING.md) · [Apache 许可证 2.0](LICENSE)
