[English](README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Desktop

The desktop app opens no server port. Use the same [paths and settings](command-line.md) as the terminal. With the executable on your PATH, run this beside [the example](README.md). On macOS use `/Applications/Kubesmith.app/Contents/MacOS/kubesmith-gui` in place of the command name.

```sh
kubesmith-gui --file demo.yaml
```

Select `demo.yaml`, then **Servers** → `studio`. Append `:6443` to the server URL. Choose **Apply** and check the changed-file indicator. Click **Save** to write only that file. **Save as…** switches to the new path. **Export without secrets** produces a separate masked copy and keeps the open file unchanged.

To open another file manually, use **Add** → **Open file**. Choose the original, an in-memory document or a saved copy. **Linker** shows relationships within the selected file only.

![Desktop](images/desktop-app.png)

## Settings

Open **Settings** to change language, appearance, sources, scan depth, ignore and backup patterns, read-only mode and separate Automatic masking patterns for exec arguments and environment variables. Preview the changes first. **Apply** saves the settings. **Cancel** discards the draft. Reload after external changes. Command-line and environment overrides are never saved.

## Appearance

System follows the system or browser preference. Light and Dark use their respective selected schemes. The terminal can follow the app, query the terminal palette or use a built-in scheme. Available color depths are Auto, Truecolor, 256 and 16.
