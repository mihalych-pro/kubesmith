# Editor solo en el navegador

El editor solo para navegador usa el shell compartido de Kubesmith y mantiene los documentos kubeconfig y los ajustes en el navegador. No se conecta a un servidor Kubesmith después de cargar la página.

## Construir y servir el editor sin conexión

Ejecuta `task gui-browser-only-build` para escribir el sitio y `SHA256SUMS` en `dist/browser-only/`. Ejecuta `task browser-only-test` para las comprobaciones del transporte local y del almacén. Construye la imagen estática sin privilegios con `task browser-only-docker-build`.

## Abrir y editar archivos

Selecciona **Añadir → Abrir archivo** o arrastra uno o varios archivos al editor. Revisa la lista y confirma la selección. Selecciona un archivo para editar sus servidores, usuarios, contextos o el texto YAML. **Vínculos** muestra las relaciones del archivo seleccionado. **Problemas** muestra los errores y las advertencias. Puedes deshacer y rehacer los cambios aplicados. El archivo original del disco se conserva intacto.

## Almacén del navegador

De forma predeterminada, los documentos permanecen en la memoria. En **Configuración**, introduce una contraseña y selecciona **Guardar localmente**. Kubesmith cifra todos los archivos abiertos y los ajustes aplicados con Web Crypto y guarda una instantánea en IndexedDB. Si vuelves a guardar, confirma que quieres sustituir la instantánea anterior. El historial y los cambios sin aplicar quedan excluidos.

Para recuperar los archivos, abre un espacio de trabajo vacío en el mismo sitio con el mismo perfil del navegador. Introduce la contraseña y selecciona **Desbloquear**. Sin la contraseña no podrás recuperar la instantánea. **Bloquear** borra la clave de la memoria. Los documentos abiertos seguirán visibles hasta que los quites o cierres la pestaña. **Eliminar datos locales** elimina la instantánea guardada.

## Ajustes y descarga

**Importar ajustes** lee un archivo de ajustes del editor en formato YAML o TOML. **Exportar ajustes** descarga los ajustes aplicados y las preferencias de fuente en formato YAML. El archivo no contiene datos de kubeconfig.

Selecciona **Descargar**, indica el nombre del archivo y revisa los resultados de la validación. De forma predeterminada, la copia incluye los secretos, como tokens, contraseñas y claves privadas. Para compartirla, selecciona **Quitar secretos (para compartir)**. Antes de enviarla, comprueba si contiene otros datos confidenciales. Los valores del documento abierto se conservan.

![Opciones de descarga del archivo activo](images/browser-download.png)

## Imagen estática

La imagen estática sirve solo los archivos de `dist/browser-only/`. No contiene servidor de workspace, catálogo de archivos ni acciones de almacenamiento del servidor. Bloquea la red después de la carga inicial para comprobar el funcionamiento sin conexión.

## Publicación y reversión

El artefacto aceptado de browser-only está en `dist/browser-only/` e incluye `SHA256SUMS`. Los tags protegidos publican una imagen multiarquitectura en cada registro configurado con el tag `browser-only-<versión>` y firman su digest con Cosign. Las versiones estables también actualizan `browser-only-latest`; las versiones preliminares conservan solo su tag de versión. La imagen no contiene el binario Rust del servidor web. Para revertir, sustituye el directorio o la imagen con prefijo publicados por el artefacto verificado anterior. El almacén del navegador conserva sus registros en el mismo origin, por lo que una reversión del sitio no los expone ni los sobrescribe.
