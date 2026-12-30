[English](README.md) · [Русский](README.ru.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [简体中文](README.zh.md)

# <img src="gui/public/branding/kubesmith-icon.png" width="40" alt=""> kubesmith

Edita conexiones de Kubernetes en la terminal, la aplicación de escritorio o el navegador. Elige un archivo kubeconfig para trabajar con sus servidores, usuarios y contextos. Consulta sus relaciones, revisa el YAML y resuelve los problemas detectados.

[Instalación](docs/es/install.md) · [Terminal](docs/es/command-line.md) · [Escritorio](docs/es/desktop-app.md) · [Modo web](docs/es/web-mode.md) · [Docker](docs/es/docker.md)

**El modo web usa una contraseña compartida cuando se configura.** Las direcciones loopback, como `127.0.0.1` y `::1`, pueden usarse sin contraseña. Una dirección wildcard o no local requiere una contraseña antes de abrir el listener. Revisa el [acceso público y las carpetas del servidor](docs/es/web-mode.md) antes de iniciar.

[Probar un kubeconfig ficticio](docs/es/README.md)

## Editor solo para navegador

Construye el editor sin servidor con `task gui-browser-only-build`. El sitio estático se escribe en `dist/browser-only/`. Los documentos permanecen en memoria hasta que habilites explícitamente el almacén cifrado del navegador. La imagen estática separada se construye con `task browser-only-docker-build`.

Usa el [editor browser-only publicado](https://mihalych-pro.github.io/kubesmith/) para la versión estable más reciente. Cada versión estable actualiza este sitio de GitHub Pages. Funciona en el navegador y no usa un servidor de Kubesmith.

![Terminal](docs/es/images/terminal.png)

![Escritorio](docs/es/images/desktop-app.png)

![Modo web](docs/es/images/web-ui.png)

[Editor en navegador](docs/es/browser-only.md)
