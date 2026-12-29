[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](README.md)

# Web 模式

Web 模式配置密码后使用一个共享密码。没有密码时可以监听任何 loopback 地址，包括 `127.0.0.1` 和 `::1`。监听 wildcard 或非本机地址时，服务器必须先配置密码才能打开端口。通过验证的客户端共享工作区，并可以打开和下载可用的服务器文件，其中可能包含凭据。

要仅在内存中试用，请使用空主目录且未配置来源的专用账户，或使用不挂载目录的 [Docker](docker.md)。目录包含服务器账户现有的 `~/.kube`、`sources.folders`、`--dir` 和位置文件夹。添加文件夹会保留默认来源。`KUBECONFIG` 和单独的文件不会添加到目录中。

```sh
kubesmith --web
```

打开输出的地址，通常是 `http://127.0.0.1:8820`。默认值可能切换到空闲端口。使用 `--listen 127.0.0.1:9000` 指定地址和端口。`--allowed-host` 可以添加其他 Host 名称。请检查 `/healthz` 是否返回 `ok`。如果本地构建的界面返回 503，请在重新构建服务器前先构建前端。

![Web 界面](images/web-ui.png)

## 密码和公共访问

请选择一个密码来源。非空的 `--web-password` 优先于非空的 `KUBESMITH_WEB_PASSWORD`，环境变量优先于所选设置文件中的 `web.password`。空值会被忽略。HTTP Basic 用户名是 `kubesmith`。服务部署建议使用环境变量或受保护的设置文件。

```sh
KUBESMITH_WEB_PASSWORD='fictional-web-pass' kubesmith --web --listen 127.0.0.1:8820
KUBESMITH_WEB_PASSWORD='fictional-web-pass' kubesmith --web --listen 0.0.0.0:8820 --allowed-host editor.example.test
```

TLS 终止、反向代理路由以及公共 Host/Origin 策略由代理处理。应用仍保留现有的请求检查。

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

## 共享、下载和移除

将 [demo.yaml](README.md) 拖入窗口，阅读警告并选择**保留在内存中**和**上传**。所有客户端都能看到已应用的修改。再次尝试前，请重新加载过期的草稿。**下载**会通过浏览器保存当前文档的副本。**移除机密信息（用于共享）**只在该副本中屏蔽识别出的机密信息。共享前请检查副本。

如果存在可写文件夹，任何客户端都可以为上传选择**保存到服务器…**。请检查目标和可能的替换。编辑已经绑定的服务器文件不会修改磁盘。`--read-only` 仍允许下载和内存编辑。关闭标签页后文档仍留在内存中。确认**从共享工作区移除**即可为所有客户端移除该文档。已经保存到磁盘的文件不会被删除。

## 内置 MCP

终端程序可以向本地代理提供同一个工作区。`--mcp` 启用 stdio 传输，`--mcp-listen` 在 `127.0.0.1:8821` 启用独立的 Streamable HTTP 端点。两个选项彼此独立，也可以与 `--web` 同时使用；所有启用的传输共享一个工作区所有者。使用 `--mcp-listen 127.0.0.1:9900` 可指定其他地址。使用 `--web --listen 0.0.0.0:8820 --mcp-listen` 时，MCP 继承 web 的 IP，并使用自己的端口。

stdio MCP 不需要 HTTP 凭据。网络 MCP 使用与 Web 模式相同的密码。loopback 监听器可以没有密码运行，但 wildcard 或非本机监听器在配置密码前不会打开。每个通过验证的客户端都拥有启动用户的相同写入权限。工具可以列出打开的文档、读取已屏蔽的 YAML、显式显示一个选定的秘密、创建或替换文档，并在检查修订版本后编辑**服务器**、**用户**和**上下文**。测试时请使用虚构文件。除非 reveal 请求明确选择某个值，否则受保护值始终保持屏蔽。

```sh
kubesmith --mcp --file ./fictional.yaml
kubesmith --web --mcp --mcp-listen 127.0.0.1:8821
```

## 外观主题

Web 使用与桌面应用相同的主题目录和外观设置。系统模式跟随浏览器的颜色偏好。主题只在本地应用，不会产生网络请求。
