[English](../en/README.md) · [Русский](../ru/README.md) · [Español](README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Instalar Kubesmith

Elige una etiqueta estable para el uso diario o una etiqueta preliminar para las pruebas. Consulta [GitHub Releases](https://github.com/mihalych-pro/kubesmith/releases) o la sección Releases de tu proyecto en GitLab. Descarga todos los archivos del mismo servicio y de la misma etiqueta. Si aún no hay versiones publicadas, compila el código como se explica más abajo.

| Sistema | Terminal y web | Escritorio |
| --- | --- | --- |
| Linux amd64 | `kubesmith-tui-linux-amd64.tar.gz` | `kubesmith-gui-linux-amd64.tar.gz` |
| Linux arm64 | `kubesmith-tui-linux-arm64.tar.gz` | `kubesmith-gui-linux-arm64.tar.gz` |
| macOS amd64 | `kubesmith-tui-macos-amd64.tar.gz` | `kubesmith-gui-macos-amd64.dmg` |
| macOS arm64 | `kubesmith-tui-macos-arm64.tar.gz` | `kubesmith-gui-macos-arm64.dmg` |
| Windows amd64 | `kubesmith-tui-windows-amd64.zip` | `kubesmith-gui-windows-amd64.zip` |
| Windows arm64 | `kubesmith-tui-windows-arm64.zip` | `kubesmith-gui-windows-arm64.zip` |

Usa `amd64` para Intel o AMD x86-64 y `arm64` para Apple silicon y otros sistemas ARM de 64 bits. La aplicación de terminal incluye el servidor web. La de escritorio se inicia por separado.

## Verificar antes de abrir

Usa una shell POSIX, Cosign 3.1.7 y `sha256sum`. SHA-256 comprueba el contenido y [Cosign](https://docs.sigstore.dev/cosign/verifying/verify/) verifica quién lo firmó. Confirma la etiqueta, el flujo de trabajo y el emisor por una vía independiente de los archivos.

**GitHub.** Sustituye la etiqueta de ejemplo por la etiqueta exacta de la versión, incluida la `v`.

```sh
export TAG="<release-tag>"
export WORKFLOW=https://github.com/mihalych-pro/kubesmith/.github/workflows/tag.yml
export ISSUER=https://token.actions.githubusercontent.com
unset TRUSTED_ROOT
```

**GitLab.** Asigna a `TAG` la etiqueta elegida, a `ISSUER` la URL aprobada del servidor GitLab y a `WORKFLOW` la URL del proyecto seguida de `//.gitlab-ci.yml` (dos barras). En `TRUSTED_ROOT` indica la ruta absoluta al JSON de la raíz de confianza de Sigstore que te facilite el administrador por separado.

Guarda `F`, `F.sha256`, `F.sigstore.json` y `F.sha256.sigstore.json` en la misma carpeta. Abre una terminal en esa carpeta. Asigna a `FILE` el nombre exacto del paquete de la tabla.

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

Comprueba que `sha256sum` devuelva `OK` para el archivo seleccionado. **Detente si falta algún archivo o falla alguna comprobación.** Para los 50 archivos, consulta [Verificar la versión completa](../../CONTRIBUTING.md#release-verification).

Para contenedores consulta la [guía de Docker](docker.md).

## Abrir la aplicación

Extrae el tar.gz o ZIP y coloca el ejecutable en un directorio de `PATH`. Ejecuta `kubesmith` para la terminal o `kubesmith-gui` para el escritorio (añade `.exe` en Windows). En macOS abre el DMG verificado y arrastra `Kubesmith.app` al acceso directo a la carpeta Aplicaciones en la misma ventana.

La aplicación de terminal para Linux es estática. La de escritorio requiere glibc 2.43 y WebKitGTK 4.1 en Linux, macOS 11 o posterior, o Windows 10 versión 1803 o posterior con WebView2, incluido Windows 11. Sigue con la [primera sesión](README.md).

## Compilar desde el código fuente

Instala las [herramientas de desarrollo](../../CONTRIBUTING.md) y ejecuta estos comandos desde la raíz del repositorio.

```sh
task gui-install
task gui-build
task build
```

Ejecuta `./target/debug/kubesmith` o usa `task gui-dev` para el escritorio. Las compilaciones locales de distribución se guardan en `dist/<platform>/<architecture>/`. Sus sumas no acreditan al editor.
