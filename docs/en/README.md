[English](README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# kubesmith

Edit Kubernetes connections in a terminal, a desktop window or a browser. Choose a kubeconfig file to work on its servers, users and contexts. Inspect the links between them, review YAML and resolve reported problems.

[Install](install.md) · [Terminal](command-line.md) · [Desktop](desktop-app.md) · [Web mode](web-mode.md) · [Docker](docker.md) · [Browser-only](browser-only.md)

## Try a fictional kubeconfig

[Install Kubesmith](install.md), then save this text as `demo.yaml` in an empty directory. It needs no credentials or running cluster.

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

Open the directory in a terminal. Run [the terminal program](command-line.md) or [the desktop app](desktop-app.md) with `--file demo.yaml`. Select `demo.yaml` if other files appear. Each editor tab, including **Linker**, works only on the active file.

Under **Servers** select `studio` and append `:6443` to the server URL. **Apply** changes the document in memory. **Cancel** discards the draft. **Undo** reverses an applied edit. Save separately to write the file.

**Web mode uses one shared password when configured.** Loopback addresses such as `127.0.0.1` and `::1` may run without a password. A wildcard or non-loopback bind requires a password before the listener opens. Review the [public access and server folders](web-mode.md) before starting.

To try the same file in a browser, follow the [web walkthrough](web-mode.md). You can also [run a container](docker.md) without sharing a host folder.

![Terminal](images/terminal.png)

![Desktop](images/desktop-app.png)

![Web mode](images/web-ui.png)
