[English](../en/README.md) · [Русский](../ru/README.md) · [Español](README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Docker

La imagen ejecuta el servidor web integrado en Linux amd64 y arm64. **El servidor usa una contraseña compartida cuando se configura.** Para trabajar sin contraseña, publica Docker solo en una dirección loopback. Una dirección wildcard o no local requiere una contraseña antes de abrir el listener. Usa datos ficticios en este ejemplo.

## Verificar la imagen

Sigue la [guía de instalación](install.md) para configurar la confianza según el servicio y la etiqueta. Instala también crane 0.22.1 y `jq`. Usa `ghcr.io/mihalych-pro/kubesmith` en GitHub. Para GitLab sustituye ese valor por la ruta del Container Registry del proyecto sin etiqueta.

Obtén de una fuente de confianza independiente el resumen completo del índice OCI, incluido `sha256:`, para `INDEX_DIGEST`, y el identificador completo del commit de la versión para `SOURCE_COMMIT`. Si el registro requiere autenticación, inicia sesión con permisos de lectura.

```sh
export REPOSITORY=ghcr.io/mihalych-pro/kubesmith
(
  set -e
  index="$REPOSITORY@${INDEX_DIGEST:?}"
  manifest=$(crane manifest "$index")
  printf '%s\n' "$manifest" | jq --exit-status '
    (.manifests | map(.platform.os + "/" + .platform.architecture) | sort) == ["linux/amd64", "linux/arm64"]
    and (.manifests | map(.digest) | unique | length) == 2'
  for digest in "$INDEX_DIGEST" $(printf '%s\n' "$manifest" | jq -r '.manifests[].digest'); do
    cosign verify --certificate-identity "${WORKFLOW:?}@refs/tags/${TAG:?}" \
      --certificate-oidc-issuer "${ISSUER:?}" --trusted-root="${TRUSTED_ROOT:-}" \
      --annotations "version=${TAG#v}" --annotations "revision=${SOURCE_COMMIT:?}" \
      "$REPOSITORY@$digest"
  done
)
```

Cosign verifica las firmas del índice y de los dos manifiestos de plataforma con la versión, el commit y el editor esperados. Detente ante cualquier error. Usa el mismo resumen para iniciar la imagen.

## Iniciar en la interfaz local

La primera ejecución no necesita carpetas del equipo. Docker solo publica el puerto en la dirección IPv4 de bucle local.

```sh
docker run --rm --env KUBESMITH_WEB_PASSWORD=choose-a-local-password -p 127.0.0.1:8820:8820 "$REPOSITORY@$INDEX_DIGEST"
```

Abre el [espacio de trabajo](http://127.0.0.1:8820/) y comprueba que el [estado](http://127.0.0.1:8820/healthz) devuelve `ok`. Envía la misma contraseña mediante HTTP Basic, por ejemplo `curl --user kubesmith:choose-a-local-password http://127.0.0.1:8820/healthz`. El proceso se ejecuta como `65532:65532` y escucha en `0.0.0.0:8820` dentro del contenedor. Detén el proceso con Ctrl+C. Al eliminar el contenedor se pierden la memoria y los archivos escritos en su capa de escritura.

Para el catálogo monta en `/home/nonroot/.kube` solo un directorio dedicado que ese usuario pueda leer. Incluso un montaje de solo lectura permite descargar archivos. Consulta el [modo web](web-mode.md) antes de compartirlos.

## Permisos de kubeconfig

El usuario predeterminado de la imagen es `65532:65532`. En un montaje nativo de Linux, un kubeconfig del host con modo `0600` pertenece al UID del host, por lo que el usuario predeterminado del contenedor no puede leerlo. Docker Desktop en macOS puede mapear el montaje mediante su máquina virtual. La imagen arm64 comprobada pudo abrir el archivo ficticio con modo `0600` usando el UID predeterminado. Usa un montaje de solo lectura fuera de `/home/nonroot` con el UID y GID del host para obtener un comportamiento determinista en distintos motores de Docker.

```sh
docker run --rm --user "$(id -u):$(id -g)" --env HOME=/tmp --env KUBESMITH_WEB_PASSWORD=choose-a-local-password \
  --volume "$HOME/.kube:/config:ro" \
  -p 127.0.0.1:8820:8820 "$REPOSITORY@$INDEX_DIGEST" \
  --web --dir /config
```

El archivo del host conserva el modo `0600` y el catálogo del servidor puede abrirlo. Docker Desktop puede no mostrar un nombre para el UID numérico, lo cual es seguro. No reduzcas los permisos del kubeconfig solo para usar el UID predeterminado.
