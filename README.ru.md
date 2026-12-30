[English](README.md) · [Русский](README.ru.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [简体中文](README.zh.md)

# <img src="gui/public/branding/kubesmith-icon.png" width="40" alt=""> kubesmith

Редактируйте подключения к Kubernetes в терминале, настольном приложении или браузере. Выберите kubeconfig, чтобы работать с его серверами, пользователями и контекстами. Просматривайте связи между ними, проверяйте YAML и исправляйте найденные ошибки.

[Установка](docs/ru/install.md) · [Терминал](docs/ru/command-line.md) · [Настольное приложение](docs/ru/desktop-app.md) · [Веб-режим](docs/ru/web-mode.md) · [Docker](docs/ru/docker.md)

**В веб-режиме используется единый пароль, если он задан.** Loopback-адреса, включая `127.0.0.1` и `::1`, можно использовать без пароля. Для wildcard- или внешнего адреса пароль обязателен до открытия порта. Перед запуском проверьте [внешний доступ и папки сервера](docs/ru/web-mode.md).

[Пример с вымышленным kubeconfig](docs/ru/README.md)

## Браузерный редактор

Соберите автономный браузерный редактор командой `task gui-browser-only-build`. Статический сайт появится в `dist/browser-only/`. Документы остаются в памяти, пока вы явно не включите зашифрованное хранилище браузера. Отдельный статический образ собирается командой `task browser-only-docker-build`.

Используйте [опубликованный браузерный редактор](https://mihalych-pro.github.io/kubesmith/) последнего стабильного релиза. Каждый стабильный релиз обновляет этот сайт GitHub Pages. Редактор работает в браузере и не использует сервер Kubesmith.

![Терминал](docs/ru/images/terminal.png)

![Настольное приложение](docs/ru/images/desktop-app.png)

![Веб-режим](docs/ru/images/web-ui.png)

[Браузерный редактор](docs/ru/browser-only.md)
