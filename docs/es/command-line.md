[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Línea de comandos

Desde la carpeta que contiene [el ejemplo](README.md), inicia el editor de terminal.

```sh
kubesmith --help
kubesmith --version
kubesmith --file demo.yaml
```

Elige `demo.yaml` con ↑ o ↓. Pulsa Tab para llegar a **Servidores**, pulsa Tab otra vez para llegar a `studio` y luego Enter. Pulsa Tab hasta la URL del servidor y añade `:6443`. F4 aplica el borrador. El indicador de cambios aparece mientras el archivo del disco permanece intacto. Ctrl+S escribe el archivo seleccionado. Sal con q desde la pantalla principal.

Pulsa `,` para abrir la configuración. La fila seleccionada permanece visible mientras te mueves con ↑ y ↓. Un terminal estrecho muestra menos atajos. Sal de la configuración con Esc y usa F1 o ? para abrir la ayuda. PageDown la desplaza.

![Terminal](images/terminal.png)

## Fuentes y opciones

El terminal y la aplicación de escritorio comparten la configuración y el descubrimiento. Al iniciar se combinan `~/.kube`, los archivos y carpetas configurados, `KUBECONFIG` y las rutas de la línea de comandos. Repite `-f/--file` y `-d/--dir` para añadir fuentes. También puedes usar rutas posicionales. Una carpeta conserva las fuentes predeterminadas.

Usa `--recursive` para una profundidad ilimitada o `--max-depth 1` para buscar solo en los hijos directos. Repite `--ignore GLOB` para excluir nombres. `--read-only` impide escribir kubeconfigs en el disco, pero permite editar en memoria.

`--config FILE` tiene prioridad sobre `KUBESMITH_CONFIG`. Elige el idioma con `--lang en|ru|es|de|zh` y el tema con `--theme system|light|dark`. Las versiones de compilación proceden de `KUBESMITH_VERSION`.

`--web-password PASSWORD` define la contraseña compartida de HTTP Basic. Tiene prioridad sobre `KUBESMITH_WEB_PASSWORD` y `web.password` en el archivo de configuración seleccionado. Los listeners sin contraseña solo se permiten en direcciones loopback.

`kubesmith --web` inicia el [servidor](web-mode.md) en lugar del editor de terminal. Rechaza `--file` e ignora las entradas de archivos individuales.
