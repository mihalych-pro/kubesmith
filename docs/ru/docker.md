[English](../en/README.md) · [Русский](README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Docker

Образ запускает встроенный веб-сервер в Linux на amd64 и arm64. **Сервер использует единый пароль, если он задан.** Для локальной работы без пароля публикуйте Docker только на loopback-адресе. Для wildcard- или внешнего адреса пароль обязателен до открытия порта. Для примера используйте вымышленные данные.

## Проверка образа

Задайте параметры доверия для источника и тега по [инструкции установки](install.md). Дополнительно установите crane 0.22.1 и `jq`. Для GitHub укажите `ghcr.io/mihalych-pro/kubesmith`. Для GitLab замените это значение путём из Container Registry проекта без тега.

Получите данные из независимого доверенного источника. В `INDEX_DIGEST` запишите полный дайджест индекса OCI с префиксом `sha256:`, в `SOURCE_COMMIT` — полный идентификатор коммита выпуска. Если реестр требует авторизации, войдите с правами на чтение.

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

Cosign проверяет подписи индекса и обоих платформенных манифестов с учётом ожидаемых версии, коммита и издателя. При любой ошибке остановитесь. Для запуска используйте тот же дайджест.

## Локальный запуск

Для первого запуска папка с хоста не нужна. Docker открывает порт только на локальном интерфейсе IPv4.

```sh
docker run --rm --env KUBESMITH_WEB_PASSWORD=choose-a-local-password -p 127.0.0.1:8820:8820 "$REPOSITORY@$INDEX_DIGEST"
```

Откройте [рабочее пространство](http://127.0.0.1:8820/) и убедитесь, что [проверка состояния](http://127.0.0.1:8820/healthz) возвращает `ok`. Передавайте тот же пароль через HTTP Basic, например `curl --user kubesmith:choose-a-local-password http://127.0.0.1:8820/healthz`. В контейнере процесс работает от `65532:65532` и слушает `0.0.0.0:8820`. Для остановки нажмите Ctrl+C. При удалении контейнера исчезнут данные из памяти и файлы, записанные в его временный слой.

Для каталога подключайте к `/home/nonroot/.kube` только специально выделенную папку, доступную этому пользователю для чтения. Даже при подключении только для чтения файлы можно скачать. Перед предоставлением доступа изучите [веб-режим](web-mode.md).

## Права доступа к kubeconfig

Пользователь образа по умолчанию — `65532:65532`. При обычном монтировании в Linux файл kubeconfig с правами `0600` принадлежит UID пользователя хоста, поэтому пользователь контейнера по умолчанию не может его прочитать. Docker Desktop в macOS может отображать монтирование через свою виртуальную машину. Проверенный arm64-образ смог открыть вымышленный файл с правами `0600` и UID по умолчанию. Для предсказуемого поведения в разных Docker используйте отдельное монтирование только для чтения вне `/home/nonroot` с UID и GID хоста.

```sh
docker run --rm --user "$(id -u):$(id -g)" --env HOME=/tmp --env KUBESMITH_WEB_PASSWORD=choose-a-local-password \
  --volume "$HOME/.kube:/config:ro" \
  -p 127.0.0.1:8820:8820 "$REPOSITORY@$INDEX_DIGEST" \
  --web --dir /config
```

Файл на хосте останется с правами `0600`, а сервер сможет открыть его. Docker Desktop может не показывать имя пользователя для числового UID, это безопасно. Не ослабляйте права kubeconfig только ради UID по умолчанию.
