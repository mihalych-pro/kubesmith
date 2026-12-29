[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# 命令行

请在包含[示例文件](README.md)的目录中启动终端编辑器。

```sh
kubesmith --help
kubesmith --version
kubesmith --file demo.yaml
```

使用 ↑ 或 ↓ 选择 `demo.yaml`。按 Tab 进入 **服务器**，再次按 Tab 选择 `studio`，然后按 Enter。继续按 Tab 移到服务器 URL 并追加 `:6443`。F4 应用草稿。文件保持不变时会显示修改标记。Ctrl+S 写入选中的文件。在主界面按 q 退出。

按 `,` 打开设置。使用 ↑ 和 ↓ 移动时，选中的行会保持可见。窄终端会显示更少的快捷键。按 Esc 离开设置，再按 F1 或 ? 打开帮助。使用 PageDown 滚动帮助。

![终端](images/terminal.png)

## 来源和选项

终端和桌面应用共享设置与扫描规则。启动时会合并 `~/.kube`、已配置的文件和文件夹、`KUBECONFIG` 以及命令行路径。重复使用 `-f/--file` 和 `-d/--dir` 可以增加来源。也可以使用位置参数路径。文件夹参数会保留默认来源。

使用 `--recursive` 扫描不限深度，使用 `--max-depth 1` 只扫描直接子项。重复使用 `--ignore GLOB` 可以排除名称。`--read-only` 禁止向磁盘写入 kubeconfig，但仍允许内存中的编辑。

`--config FILE` 的优先级高于 `KUBESMITH_CONFIG`。使用 `--lang en|ru|es|de|zh` 选择语言，使用 `--theme system|light|dark` 选择主题。构建版本来自 `KUBESMITH_VERSION`。

`--web-password PASSWORD` 设置共享的 HTTP Basic 密码。它优先于 `KUBESMITH_WEB_PASSWORD` 和所选设置文件中的 `web.password`。没有密码的监听器只允许使用 loopback 地址。

`kubesmith --web` 会启动[服务器](web-mode.md)，而不是终端编辑器。它会拒绝 `--file`，并忽略单独的文件输入。
