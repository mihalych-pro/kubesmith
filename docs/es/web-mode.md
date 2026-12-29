[English](../en/README.md) · [Русский](../ru/README.md) · [Español](README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Modo web

El modo web usa una única contraseña cuando está configurada. El modo sin contraseña está permitido en cualquier dirección loopback, incluida `127.0.0.1` y `::1`. Una dirección wildcard o no local requiere una contraseña antes de abrir el listener. Todos los clientes que superen la puerta comparten el espacio de trabajo y pueden abrir y descargar archivos elegibles, incluidas las credenciales.

Usa una cuenta dedicada con un directorio personal vacío y sin fuentes configuradas para una prueba solo en memoria, o usa [Docker](docker.md) sin montajes. El catálogo incluye el `~/.kube` existente de la cuenta del servidor, `sources.folders`, `--dir` y las carpetas posicionales. Añadir una carpeta conserva las fuentes predeterminadas. `KUBECONFIG` y los archivos individuales no completan el catálogo.

```sh
kubesmith --web
```

Abre la dirección impresa, normalmente `http://127.0.0.1:8820`. El valor predeterminado puede cambiar a un puerto libre. Usa `--listen 127.0.0.1:9000` para indicar una dirección y un puerto concretos. `--allowed-host` permite otro nombre Host. Comprueba que `/healthz` devuelve `ok`. Si la interfaz responde 503 en una compilación local, construye el frontend antes de volver a compilar el servidor.

![Interfaz web](images/web-ui.png)

## Contraseña y acceso público

Elige una fuente de contraseña. El valor no vacío de `--web-password` tiene prioridad sobre `KUBESMITH_WEB_PASSWORD`, que tiene prioridad sobre `web.password` en el archivo de configuración seleccionado. Los valores vacíos se ignoran. El usuario HTTP Basic es `kubesmith`. Para servicios, usa una variable de entorno o un archivo de configuración protegido.

```sh
KUBESMITH_WEB_PASSWORD='fictional-web-pass' kubesmith --web --listen 127.0.0.1:8820
KUBESMITH_WEB_PASSWORD='fictional-web-pass' kubesmith --web --listen 0.0.0.0:8820 --allowed-host editor.example.test
```

TLS, el enrutamiento del reverse proxy y la política pública de Host/Origin pertenecen al proxy. La aplicación conserva sus comprobaciones de solicitudes existentes.

### nginx

```nginx
server {
    listen 443 ssl;
    server_name editor.example.test;

    location / {
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_pass http://127.0.0.1:8820;
    }
}
```

### Traefik

```yaml
http:
  routers:
    kubesmith:
      rule: Host(`editor.example.test`)
      entryPoints: [websecure]
      service: kubesmith
      tls: {}
  services:
    kubesmith:
      loadBalancer:
        passHostHeader: true
        servers:
          - url: http://127.0.0.1:8820
```

### Caddy

```caddyfile
editor.example.test {
    reverse_proxy 127.0.0.1:8820 {
        header_up Host {host}
        header_up X-Forwarded-Proto {scheme}
    }
}
```

## Compartir, descargar y eliminar

Arrastra [demo.yaml](README.md) a la ventana, revisa la advertencia y elige **Mantener en memoria** y **Subir**. Todos ven las ediciones aplicadas. Recarga un borrador obsoleto antes de volver a intentarlo. **Descargar** guarda una copia del documento actual en el navegador. **Quitar secretos (para compartir)** enmascara los secretos reconocidos solo en esa copia. Revísala antes de compartirla.

Con una carpeta escribible, cualquier cliente puede elegir **Guardar en el servidor…** para una carga. Revisa el destino y cualquier reemplazo. Editar un archivo de servidor ya vinculado no cambia el disco. `--read-only` sigue permitiendo descargas y ediciones en memoria. Al cerrar la pestaña, el documento permanece en memoria. Confirma **Eliminar del espacio compartido** para quitarlo para todos. Los archivos que ya estén guardados en disco permanecen.

## MCP integrado

El binario de terminal puede ofrecer el mismo espacio de trabajo a agentes locales. `--mcp` activa el transporte stdio. `--mcp-listen` activa un punto Streamable HTTP separado en `127.0.0.1:8821`. Las opciones son independientes y pueden usarse con `--web`; todos los transportes comparten un solo propietario del espacio de trabajo. Usa `--mcp-listen 127.0.0.1:9900` para elegir otra dirección. Con `--web --listen 0.0.0.0:8820 --mcp-listen`, MCP hereda la IP de web y conserva su propio puerto.

MCP stdio no requiere credenciales HTTP. El MCP de red usa la misma contraseña que el modo web. Un listener loopback puede funcionar sin contraseña, pero uno wildcard o no local no se abre sin una contraseña configurada. Cada cliente autenticado usa los mismos permisos de escritura del usuario que inició el proceso. Las herramientas enumeran documentos abiertos, leen YAML enmascarado, revelan un secreto seleccionado explícitamente, crean o reemplazan documentos y editan **Servidores**, **Usuarios** y **Contextos** con comprobación de revisiones. Usa archivos ficticios para probar. Los valores protegidos permanecen enmascarados salvo que reveal seleccione explícitamente un valor.

```sh
kubesmith --mcp --file ./fictional.yaml
kubesmith --web --mcp --mcp-listen 127.0.0.1:8821
```

## Temas de apariencia

La web usa el mismo catálogo y la misma configuración que la aplicación desktop. El modo Sistema sigue la preferencia de color del navegador. El tema se aplica localmente y no genera solicitudes de red.
