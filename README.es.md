[English](README.md) · [Русский](README.ru.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [简体中文](README.zh.md)

# <img src="gui/public/branding/kubesmith-icon.png" width="40" alt=""> kubesmith

Kubesmith es un **editor de archivos kubeconfig** para Kubernetes. Abre varios archivos, comprueba qué servidor y usuario utiliza cada contexto, corrige referencias rotas y exporta una copia para tu equipo. Puedes editar los archivos sin conectarte a un clúster.

[Abrir el editor en el navegador](https://mihalych-pro.github.io/kubesmith/) · [Descargar la última versión](https://github.com/mihalych-pro/kubesmith/releases/latest) · [Probar un archivo de ejemplo](docs/es/README.md) · [Instalación](#instalación)

## Elige un modo

| Modo | Cuándo usarlo | Dónde se guardan los archivos |
| --- | --- | --- |
| [Terminal (TUI)](docs/es/command-line.md) | Para trabajar en la consola o por SSH. | Los archivos permanecen en el equipo que ejecuta `kubesmith`. |
| [Escritorio (GUI)](docs/es/desktop-app.md) | Para editar archivos locales en una ventana con formularios y atajos de teclado. | `kubesmith-gui` abre los archivos directamente sin iniciar un servidor web. |
| [Servidor web](docs/es/web-mode.md) · [Docker](docs/es/docker.md) | Para compartir un espacio de trabajo entre varios navegadores. | El servidor mantiene los archivos subidos en memoria. Los usuarios también pueden abrir archivos del servidor y guardar los que suban en las carpetas configuradas. |
| [Solo navegador](docs/es/browser-only.md) · [GitHub Pages](https://mihalych-pro.github.io/kubesmith/) | Para trabajar en privado en el navegador o alojar el sitio estático en Docker. | El navegador procesa los archivos localmente con WebAssembly. Puedes guardar una instantánea cifrada en el navegador. |

## Funciones del editor

Todas las pestañas trabajan con **el archivo seleccionado**. Cambia de archivo para consultar otra configuración. Al aplicar un cambio, el documento se actualiza en memoria. Puedes deshacer y rehacer los cambios antes de guardar el archivo o descargar una copia.

- **Servidores** — cambia la URL de la API de Kubernetes, los ajustes de TLS, los certificados de las autoridades de certificación y el proxy.
- **Usuarios** — configura tokens, certificados de cliente, autenticación básica y complementos `exec`. Elige una plantilla para AWS EKS, GKE, Azure, OIDC, Teleport, DigitalOcean o Deckhouse, o define tu propio comando.
- **Contextos y vínculos** — vincula un servidor con un usuario, establece el espacio de nombres y el contexto actual y consulta las referencias antes de cambiar el nombre de una entrada.
- **YAML y problemas** — edita el YAML directamente, localiza errores de sintaxis, revisa las advertencias y aplica las correcciones sugeridas cuando estén disponibles.
- **Credenciales** — consulta la cabecera, los campos y la fecha de caducidad de un JWT sin verificar su firma. Elige **Automático**, **Secreto** o **Texto** para cada argumento y variable de entorno de `exec`.

**Las descargas incluyen los secretos de forma predeterminada.** Para compartir un archivo, elige la opción de eliminar los secretos reconocidos. Revisa la copia antes de enviarla. El editor conserva los valores originales.

La interfaz está disponible en español, inglés, ruso, alemán y chino simplificado. Elige un esquema de colores claro u oscuro, sigue el tema del sistema o usa la paleta de la terminal en la TUI.

## Plataformas compatibles

| Plataforma | Arquitecturas | TUI con servidor web y MCP | Aplicación de escritorio |
| --- | --- | --- | --- |
| Linux | amd64, arm64 | Binario estático en `.tar.gz` | `.tar.gz` · glibc 2.43 y WebKitGTK 4.1 |
| macOS | Intel, Apple silicon | `.tar.gz` | `.dmg` con Kubesmith.app · macOS 11 o posterior |
| Windows | amd64, arm64 | `.zip` | `.zip` · Windows 10 versión 1803 o posterior con WebView2 |

Ambas imágenes de Docker admiten `linux/amd64` y `linux/arm64`. Si GitHub Container Registry (GHCR) requiere autenticación, inicia sesión con permisos de lectura para el paquete.

## Instalación

Puedes instalar el editor de terminal (`kubesmith`), la aplicación de escritorio (`kubesmith-gui`) o ambos. Ejecuta el comando de cada paquete que quieras instalar.

[Descargar y verificar una versión manualmente](docs/es/install.md).

### [Homebrew](https://github.com/mihalych-pro/homebrew-tap) · macOS y Linux

```sh
brew install mihalych-pro/tap/kubesmith
brew install --cask mihalych-pro/tap/kubesmith-gui
```

### [Scoop](https://github.com/mihalych-pro/scoop) · Windows

Añade el repositorio de paquetes una sola vez desde PowerShell.

```powershell
scoop bucket add mihalych-pro https://github.com/mihalych-pro/scoop
```

Después, instala uno o ambos paquetes.

```powershell
scoop install mihalych-pro/kubesmith
scoop install mihalych-pro/kubesmith-gui
```

## Inicio local

Ejecuta uno de estos comandos en la carpeta que contiene el [archivo de ejemplo `demo.yaml`](docs/es/README.md).

```sh
kubesmith --file demo.yaml
kubesmith-gui --file demo.yaml
```

Si aparecen varios archivos, selecciona `demo.yaml`. En **Servidores**, abre `studio` para ver la URL de la API. En la TUI, selecciona el archivo con las flechas, pulsa Tab dos veces para llegar a `studio` y luego pulsa Intro.

Si usas la imagen DMG en macOS, arrastra Kubesmith.app a Aplicaciones. Para iniciar la interfaz gráfica desde la terminal, usa `/Applications/Kubesmith.app/Contents/MacOS/kubesmith-gui`.

La TUI y la GUI comparten la configuración y las reglas de búsqueda. Ambas consultan `~/.kube`, las fuentes configuradas, `KUBECONFIG` y las rutas indicadas con `--file` o `--dir`. Usa `--read-only` para impedir la escritura en archivos kubeconfig.

## Iniciar un servidor web compartido

Ejecuta `kubesmith --web` y abre la dirección que aparece en la terminal, normalmente [http://127.0.0.1:8820](http://127.0.0.1:8820). Cualquier persona con acceso puede editar documentos compartidos y descargar credenciales. Revisa primero `~/.kube` de la cuenta del servidor y las [carpetas configuradas](docs/es/web-mode.md). Al cerrar la pestaña, los archivos subidos permanecen en el servidor.

Solo las direcciones de bucle local como `127.0.0.1` y `::1` permiten el acceso sin contraseña. Para Docker, primero define y exporta la variable `KUBESMITH_WEB_PASSWORD` en la terminal. El servidor escucha en todas las interfaces dentro del contenedor. Este ejemplo publica el puerto solo en el equipo local.

```sh
docker run --rm --publish 127.0.0.1:8820:8820 \
  --env KUBESMITH_WEB_PASSWORD ghcr.io/mihalych-pro/kubesmith:latest
```

Inicia sesión con el usuario `kubesmith` y la contraseña compartida. Consulta la [guía de Docker](docs/es/docker.md) para montar carpetas y la [guía del modo web](docs/es/web-mode.md) para ver ejemplos de TLS y proxy inverso.

## Ejecutar el editor solo en el navegador

[GitHub Pages](https://mihalych-pro.github.io/kubesmith/) ofrece la última versión estable. Las versiones preliminares no actualizan el sitio. Para alojar el editor en tu propio equipo, ejecuta la imagen de nginx con el sitio estático y abre [http://127.0.0.1:8080](http://127.0.0.1:8080).

```sh
docker run --rm --publish 127.0.0.1:8080:8080 \
  ghcr.io/mihalych-pro/kubesmith:browser-only-latest
```

Una vez cargada la página, puedes trabajar sin conexión. Los archivos permanecen en memoria de forma predeterminada. Antes de cerrar la pestaña, descarga una copia o guarda en IndexedDB una instantánea cifrada de los archivos abiertos y la configuración. Para restaurarla, usa el mismo sitio, perfil de navegador y frase de contraseña. Consulta la [guía de almacenamiento en el navegador y compilación local](docs/es/browser-only.md).

Desde el directorio del código fuente, ejecuta `task gui-browser-only-build` para generar el sitio en `dist/browser-only/` o `task browser-only-docker-build` para crear la imagen local `kubesmith/browser-only:local`.

## Conectar un cliente MCP

Usa `kubesmith --mcp` para stdio o `kubesmith --mcp-listen 127.0.0.1:8821` para Streamable HTTP. Añade `--web` para compartir el espacio de trabajo con el navegador. Las [herramientas MCP](docs/es/web-mode.md) pueden leer YAML con los secretos enmascarados, revelar un secreto seleccionado y editar documentos. Concede acceso solo a clientes de confianza.

## Capturas de pantalla

| Terminal | Escritorio |
| --- | --- |
| ![Editor de terminal](docs/es/images/terminal.png) | ![Editor de escritorio](docs/es/images/desktop-app.png) |
| **Espacio de trabajo web compartido** | **Opciones de descarga en el navegador** |
| ![Modo web](docs/es/images/web-ui.png) | ![Descarga con o sin secretos](docs/es/images/browser-download.png) |

[Cómo contribuir](CONTRIBUTING.md) · [Licencia Apache 2.0](LICENSE)
