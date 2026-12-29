[English](README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Terminal

From the directory containing [the example](README.md), start the terminal editor.

```sh
kubesmith --help
kubesmith --version
kubesmith --file demo.yaml
```

Choose `demo.yaml` with ↑ or ↓. Press Tab to reach **Servers**, Tab again to reach `studio`, then Enter. Tab to the server URL and append `:6443`. F4 applies the draft. The change indicator appears while the file on disk stays intact. Ctrl+S writes the selected file. Quit with q from the main screen.

Press `,` for settings. The selected row stays in view as you move with ↑ and ↓. A narrow terminal shows fewer shortcuts. Leave settings with Esc, then use F1 or ? for help and PageDown to scroll.

![Terminal](images/terminal.png)

## Sources and options

The terminal and desktop share settings and discovery. Startup combines `~/.kube`, configured files and folders, `KUBECONFIG` and command-line paths. Repeat `-f/--file` and `-d/--dir` to add sources. Positional paths work too. A directory argument keeps the default sources.

Use `--recursive` for unlimited depth or `--max-depth 1` for direct children. Repeat `--ignore GLOB` to exclude names. `--read-only` prevents disk writes to kubeconfigs but permits in-memory edits.

`--config FILE` takes precedence over `KUBESMITH_CONFIG`. Select a language with `--lang en|ru|es|de|zh` and a theme with `--theme system|light|dark`. Build versions come from `KUBESMITH_VERSION`.

`--web-password PASSWORD` sets the shared HTTP Basic password. The flag wins over `KUBESMITH_WEB_PASSWORD` and `web.password` in the selected settings file. Passwordless listeners are limited to loopback addresses.

`kubesmith --web` starts the [server](web-mode.md) instead of the terminal editor. It rejects `--file` and ignores individual file inputs.
