[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](README.md)

# kubesmith

在终端、桌面应用或浏览器中编辑 Kubernetes 连接。选择一个 kubeconfig 文件来处理其中的服务器、用户和上下文。查看它们之间的关系，检查 YAML 并解决报告的问题。

[安装](install.md) · [终端](command-line.md) · [桌面应用](desktop-app.md) · [Web 模式](web-mode.md) · [Docker](docker.md) · [仅浏览器](browser-only.md)

## 试用虚构的 kubeconfig

[安装 Kubesmith](install.md)，然后将以下文本保存到空目录中的 `demo.yaml`。它不需要凭据或正在运行的集群。

```yaml
apiVersion: v1
kind: Config
clusters:
- name: studio
  cluster:
    server: https://studio.example.test
users:
- name: alex
  user: {}
contexts:
- name: studio
  context:
    cluster: studio
    user: alex
    namespace: demo
current-context: studio
```

在终端中打开该目录。使用 `--file demo.yaml` 运行[终端程序](command-line.md)或[桌面应用](desktop-app.md)。如果出现其他文件，请选择 `demo.yaml`。编辑器的每个标签页（包括 **关联**）都只处理当前文件。

在 **服务器** 中选择 `studio`，在服务器 URL 后追加 `:6443`。**应用** 修改内存中的文档。**取消** 放弃草稿。**撤销** 撤销已应用的修改。请单独保存文件以写入磁盘。

**Web 模式配置后使用一个共享密码。** `127.0.0.1` 和 `::1` 等 loopback 地址可以没有密码。监听 wildcard 或非本机地址时，必须先配置密码。启动前请查看[公共访问和服务器文件夹](web-mode.md)。

要在浏览器中试用同一个文件，请按照 [Web 使用说明](web-mode.md) 操作。也可以[运行容器](docker.md)，而不共享主机文件夹。

![终端](images/terminal.png)

![桌面应用](images/desktop-app.png)

![Web 模式](images/web-ui.png)
