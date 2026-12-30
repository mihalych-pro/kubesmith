[English](README.md) · [Русский](README.ru.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [简体中文](README.zh.md)

# <img src="gui/public/branding/kubesmith-icon.png" width="40" alt=""> kubesmith

在终端、桌面应用或浏览器中编辑 Kubernetes 连接。选择一个 kubeconfig 文件来处理其中的服务器、用户和上下文。查看它们之间的关系，检查 YAML 并解决报告的问题。

[安装](docs/zh/install.md) · [终端](docs/zh/command-line.md) · [桌面应用](docs/zh/desktop-app.md) · [Web 模式](docs/zh/web-mode.md) · [Docker](docs/zh/docker.md)

**Web 模式配置后使用一个共享密码。** `127.0.0.1` 和 `::1` 等 loopback 地址可以没有密码。监听 wildcard 或非本机地址时，必须先配置密码。启动前请查看[公共访问和服务器文件夹](docs/zh/web-mode.md)。

[试用虚构的 kubeconfig](docs/zh/README.md)

## 仅浏览器编辑器

使用 `task gui-browser-only-build` 构建无需服务器的编辑器。静态站点写入 `dist/browser-only/`。除非明确启用加密浏览器存储，否则文档只保存在内存中。使用 `task browser-only-docker-build` 构建独立的静态镜像。

使用[已发布的浏览器编辑器](https://mihalych-pro.github.io/kubesmith/)访问最新稳定版本。每个稳定版本都会更新此 GitHub Pages 网站。编辑器在浏览器中运行，不使用 Kubesmith 服务器。

![终端](docs/zh/images/terminal.png)

![桌面应用](docs/zh/images/desktop-app.png)

![Web 模式](docs/zh/images/web-ui.png)

[仅浏览器编辑器](docs/zh/browser-only.md)
