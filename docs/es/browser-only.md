# Editor solo en el navegador

El editor solo para navegador usa el shell compartido de Kubesmith y mantiene los documentos kubeconfig y los ajustes en el navegador. No se conecta a un servidor Kubesmith después de cargar la página.

## Construir y servir el editor sin conexión

Ejecuta `task gui-browser-only-build` para escribir el sitio y `SHA256SUMS` en `dist/browser-only/`. Ejecuta `task browser-only-test` para las comprobaciones del transporte local y del almacén. Construye la imagen estática sin privilegios con `task browser-only-docker-build`.

## Almacén del navegador

Los documentos permanecen en memoria de forma predeterminada. Activa el almacén del navegador solo si necesitas persistencia. El almacén cifra los registros con Web Crypto antes de escribirlos en IndexedDB. La contraseña y la clave permanecen en memoria. Si pierdes la contraseña, no podrás desbloquear los registros locales.

## Ajustes y exportación

Usa **Importar ajustes** y **Exportar ajustes** para los ajustes en formato YAML o TOML. Estas operaciones no incluyen datos de kubeconfig.

Selecciona **Descargar con secretos** para guardar el archivo kubeconfig activo completo. Lee la advertencia y confirma la descarga. El navegador guarda el archivo localmente sin enviarlo a un servidor. El archivo puede contener tokens, contraseñas y claves privadas. Protégelo como si fuera una contraseña.

![Advertencia antes de descargar un archivo con secretos](images/browser-download.png)

## Imagen estática

La imagen estática sirve solo los archivos de `dist/browser-only/`. No contiene servidor de workspace, catálogo de archivos ni acciones de almacenamiento del servidor. Bloquea la red después de la carga inicial para comprobar el funcionamiento sin conexión.

## Publicación y reversión

El artefacto aceptado de browser-only está en `dist/browser-only/` e incluye `SHA256SUMS`. Los tags protegidos publican una imagen multiarquitectura en cada registro configurado con el tag `browser-only-<versión>` y firman su digest con Cosign. Las versiones estables también actualizan `browser-only-latest`; las versiones preliminares conservan solo su tag de versión. La imagen no contiene el binario Rust del servidor web. Para revertir, sustituye el directorio o la imagen con prefijo publicados por el artefacto verificado anterior. El almacén del navegador conserva sus registros en el mismo origin, por lo que una reversión del sitio no los expone ni los sobrescribe.
