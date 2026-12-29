[English](README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Web mode

**Web mode uses one shared password when configured.** Passwordless mode is allowed on any loopback address, including `127.0.0.1` and `::1`. A wildcard or non-loopback bind requires a password before the server opens its listener. Everyone who passes the gate shares the workspace and can open and download eligible server files, including credentials. Review the [server folders](web-mode.md) before starting.

Use a dedicated account with an empty home and no configured sources for a memory-only trial, or use [Docker](docker.md) without mounts. The catalog includes the server account’s existing `~/.kube`, `sources.folders`, `--dir` and positional folders. Adding a folder keeps the default. `KUBECONFIG` and individual files do not populate the catalog.

```sh
kubesmith --web
```

Open the printed address, normally `http://127.0.0.1:8820`. The default can fall back to a free port. Use `--listen 127.0.0.1:9000` for a specific address and port. `--allowed-host` permits an additional Host name. Check `/healthz` for `ok`. If the UI returns 503 in a local build, build the frontend before rebuilding the server.

![Web mode](images/web-ui.png)

## Password and public access

Choose one password source. The non-empty `--web-password` flag wins over non-empty `KUBESMITH_WEB_PASSWORD`, which wins over `web.password` in the selected settings file. Empty values are ignored. The HTTP Basic username is `kubesmith`. Use an environment variable or a protected settings file for service deployments.

```sh
KUBESMITH_WEB_PASSWORD='fictional-web-pass' kubesmith --web --listen 127.0.0.1:8820
KUBESMITH_WEB_PASSWORD='fictional-web-pass' kubesmith --web --listen 0.0.0.0:8820 --allowed-host editor.example.test
```

Kubesmith keeps TLS termination, reverse proxy routing and public Host/Origin policy at the proxy. The application still applies its existing request checks.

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

## Share, download and remove

Drop [demo.yaml](README.md) into the window, review the warning and choose **Keep in memory** and **Upload**. Applied edits are visible to everyone. Reload a stale draft before trying again. **Download** saves a browser copy of the current document. **Remove secrets (for sharing)** masks recognized secrets only in that copy. Inspect it before sharing.

With a writable folder, any client can choose **Save to server…** for an upload. Review the destination and any replacement. Editing an already bound server file leaves disk contents unchanged. `--read-only` still allows downloads and memory edits. Closing the tab leaves the document in memory. Confirm **Remove from shared workspace** to remove it for everyone. Files already saved to disk remain.

## Embedded MCP

The terminal binary can expose the same host-owned workspace to local agents. `--mcp` enables the stdio transport. `--mcp-listen` enables a separate Streamable HTTP endpoint on `127.0.0.1:8821`. These flags are independent and may run together with `--web`; all enabled transports share one workspace owner. Use `--mcp-listen 127.0.0.1:9900` to choose another address. With `--web --listen 0.0.0.0:8820 --mcp-listen`, MCP inherits the web bind IP and keeps its own port.

Stdio MCP does not require HTTP credentials. Network MCP uses the same password as web mode. A loopback listener may run without a password, while a wildcard or non-loopback listener fails before binding unless the password is configured. Every authenticated client can invoke the advertised tools with the same local write authority as the launching user. Tools list open documents, read masked YAML, reveal an explicitly selected secret, create or replace documents, and edit Servers, Users and Contexts with revision checks. Use fictional files when testing. Protected values remain masked unless a reveal request explicitly selects one value.

```sh
kubesmith --mcp --file ./fictional.yaml
kubesmith --web --mcp --mcp-listen 127.0.0.1:8821
```

## Appearance

System follows the system or browser preference. Light and Dark use their respective selected schemes. The terminal can follow the app, query the terminal palette or use a built-in scheme. Available color depths are Auto, Truecolor, 256 and 16.
