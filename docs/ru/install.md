[English](../en/README.md) · [Русский](README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Установка Kubesmith

Для повседневной работы выберите стабильный тег, а для тестирования — тег предварительного выпуска. Откройте [GitHub Releases](https://github.com/mihalych-pro/kubesmith/releases) или раздел Releases проекта в GitLab. Скачивайте все файлы одного тега из одного источника. Если выпусков ещё нет, соберите приложение по инструкции ниже.

| Система | Терминал и веб | Настольное приложение |
| --- | --- | --- |
| Linux amd64 | `kubesmith-tui-linux-amd64.tar.gz` | `kubesmith-gui-linux-amd64.tar.gz` |
| Linux arm64 | `kubesmith-tui-linux-arm64.tar.gz` | `kubesmith-gui-linux-arm64.tar.gz` |
| macOS amd64 | `kubesmith-tui-macos-amd64.tar.gz` | `kubesmith-gui-macos-amd64.dmg` |
| macOS arm64 | `kubesmith-tui-macos-arm64.tar.gz` | `kubesmith-gui-macos-arm64.dmg` |
| Windows amd64 | `kubesmith-tui-windows-amd64.zip` | `kubesmith-gui-windows-amd64.zip` |
| Windows arm64 | `kubesmith-tui-windows-arm64.zip` | `kubesmith-gui-windows-arm64.zip` |

Для Intel и AMD x86-64 выберите `amd64`, для Apple silicon и других 64-разрядных процессоров ARM — `arm64`. Веб-сервер встроен в терминальную версию. Настольное приложение запускается отдельно.

## Проверка перед запуском

Понадобятся оболочка POSIX, Cosign 3.1.7 и `sha256sum`. SHA-256 проверяет целостность файла, а [Cosign](https://docs.sigstore.dev/cosign/verifying/verify/) — кто его подписал. Узнайте ожидаемые тег, адрес процесса сборки и издателя удостоверения из независимого источника.

**GitHub.** Замените тег в примере точным тегом выпуска вместе с начальной буквой `v`.

```sh
export TAG="<release-tag>"
export WORKFLOW=https://github.com/mihalych-pro/kubesmith/.github/workflows/tag.yml
export ISSUER=https://token.actions.githubusercontent.com
unset TRUSTED_ROOT
```

**GitLab.** Задайте тег в `TAG`, доверенный адрес сервера GitLab в `ISSUER` и адрес проекта с окончанием `//.gitlab-ci.yml` в `WORKFLOW`. Сохраните обе косые черты. В `TRUSTED_ROOT` укажите абсолютный путь к JSON-файлу корня доверия Sigstore, полученному отдельно от администратора.

Сохраните `F`, `F.sha256`, `F.sigstore.json` и `F.sha256.sigstore.json` в одной папке. Откройте в ней терминал. В переменной `FILE` укажите точное имя пакета из таблицы.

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

Убедитесь, что `sha256sum` выводит `OK` для выбранного файла. **Если файла нет или проверка завершилась ошибкой, остановитесь.** Для всех 50 файлов см. [проверку полного выпуска](../../CONTRIBUTING.md#release-verification).

Для контейнеров см. [инструкцию по Docker](docker.md).

## Запуск приложения

Распакуйте tar.gz или ZIP. Поместите исполняемый файл в каталог из `PATH`. Запустите `kubesmith` для терминала или `kubesmith-gui` для настольного интерфейса (в Windows добавьте `.exe`). На macOS откройте проверенный DMG и перетащите `Kubesmith.app` на ярлык папки «Программы» в том же окне.

Терминальное приложение для Linux собрано статически. Для графической версии нужны glibc 2.43 и WebKitGTK 4.1 в Linux, macOS 11 или новее либо Windows 10 версии 1803 и выше с WebView2, включая Windows 11. Перейдите к [первому запуску](README.md).

## Сборка из исходников

Установите [инструменты разработки](../../CONTRIBUTING.md) и выполните команды из корня репозитория.

```sh
task gui-install
task gui-build
task build
```

Запустите `./target/debug/kubesmith` или `task gui-dev` для графического интерфейса. Локальные задачи сборки релизов помещают файлы в `dist/<platform>/<architecture>/`. Их контрольные суммы не подтверждают издателя.
