[English](../en/README.md) · [Русский](../ru/README.md) · [Español](README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Aplicación de escritorio

La aplicación de escritorio no abre ningún puerto del servidor. Usa las mismas [rutas y opciones](command-line.md) que el terminal. Con el ejecutable en `PATH`, ejecútalo junto al [ejemplo](README.md). En macOS usa `/Applications/Kubesmith.app/Contents/MacOS/kubesmith-gui` en lugar del nombre del comando.

```sh
kubesmith-gui --file demo.yaml
```

Selecciona `demo.yaml` y después **Servidores** → `studio`. Añade `:6443` a la URL del servidor. Elige **Aplicar** y comprueba el indicador de cambios. Pulsa **Guardar** para escribir solo ese archivo. **Guardar como…** cambia la ruta del documento. **Exportar sin secretos** crea una copia independiente con los secretos enmascarados y mantiene sin cambios el archivo abierto.

Para abrir otro archivo manualmente, usa **Añadir** → **Abrir archivo**. Elige el original, un documento en memoria o una copia guardada. **Vínculos** muestra las relaciones solo dentro del archivo seleccionado.

![Aplicación de escritorio](images/desktop-app.png)

## Editor de configuración

Abre **Configuración** para cambiar el idioma, la apariencia, las fuentes, la profundidad de búsqueda, los patrones de exclusión y de copias de seguridad, el modo de solo lectura y los patrones de enmascaramiento Automático independientes para argumentos y variables de entorno de exec. Previsualiza primero los cambios. **Aplicar** guarda la configuración. **Cancelar** descarta el borrador. Recarga después de cambios externos. Las sobreescrituras de la línea de comandos y del entorno nunca se guardan.

## Temas de apariencia

El modo Sistema sigue la preferencia del sistema o del navegador. Los modos Claro y Oscuro usan sus respectivos temas seleccionados. TUI puede seguir el tema de la aplicación, consultar la paleta del terminal o usar un tema integrado. Las profundidades de color disponibles son Automática, Truecolor, 256 y 16.
