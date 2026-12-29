[English](../en/README.md) · [Русский](../ru/README.md) · [Español](README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# kubesmith

Edita conexiones de Kubernetes en la terminal, la aplicación de escritorio o el navegador. Elige un archivo kubeconfig para trabajar con sus servidores, usuarios y contextos. Consulta sus relaciones, revisa el YAML y resuelve los problemas detectados.

[Instalación](install.md) · [Terminal](command-line.md) · [Escritorio](desktop-app.md) · [Modo web](web-mode.md) · [Docker](docker.md) · [Solo navegador](browser-only.md)

## Probar un kubeconfig ficticio

[Instala Kubesmith](install.md) y guarda este texto como `demo.yaml` en una carpeta vacía. No necesita credenciales ni un clúster en ejecución.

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

Abre la carpeta en un terminal. Ejecuta [el programa de terminal](command-line.md) o [la aplicación de escritorio](desktop-app.md) con `--file demo.yaml`. Si aparecen otros archivos, selecciona `demo.yaml`. Cada pestaña del editor, incluida **Vínculos**, funciona solo con el archivo activo.

En **Servidores**, selecciona `studio` y añade `:6443` a la URL del servidor. **Aplicar** cambia el documento en memoria. **Cancelar** descarta el borrador. **Deshacer** invierte una edición aplicada. Guarda por separado para escribir el archivo.

**El modo web usa una contraseña compartida cuando se configura.** Las direcciones loopback, como `127.0.0.1` y `::1`, pueden ejecutarse sin contraseña. Una dirección wildcard o no local requiere una contraseña antes de abrir el listener. Revisa el [acceso público y las carpetas del servidor](web-mode.md) antes de iniciar.

Para probar el mismo archivo en un navegador, sigue el [recorrido web](web-mode.md). También puedes [ejecutar un contenedor](docker.md) sin compartir una carpeta del host.

![Terminal](images/terminal.png)

![Escritorio](images/desktop-app.png)

![Modo web](images/web-ui.png)
