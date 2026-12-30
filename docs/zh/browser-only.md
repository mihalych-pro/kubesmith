# 仅浏览器编辑器

仅浏览器编辑器使用 Kubesmith 的共享界面，并在浏览器中保存 kubeconfig 文档和设置。页面加载后不会连接 Kubesmith 服务器。

## 构建并提供离线编辑器

运行 `task gui-browser-only-build` 将站点和 `SHA256SUMS` 写入 `dist/browser-only/`。运行 `task browser-only-test` 检查本地传输和存储。使用 `task browser-only-docker-build` 构建独立的非 root 静态镜像。

## 浏览器存储

文档默认只保存在内存中。只有需要跨访问保存时才启用浏览器存储。存储会使用 Web Crypto 加密记录，再写入 IndexedDB。密码和密钥只存在内存中。丢失密码后无法解锁本地记录。

## 设置与导出

使用**导入设置**和**导出设置**处理 YAML 或 TOML 格式的设置。这些操作不包含 kubeconfig 数据。

选择**下载（含敏感信息）**可保存完整的当前 kubeconfig 文件。请阅读警告并确认下载。浏览器将文件保存到本地，不会将其发送到服务器。文件可能包含令牌、密码和私钥。请像保护密码一样保护此文件。

![下载含敏感信息的文件前的警告](images/browser-download.png)

## 静态镜像

静态镜像只提供 `dist/browser-only/` 中的文件，不包含 workspace 服务器、文件目录或服务器存储操作。页面首次加载后阻断网络即可验证离线保证。

## 发布与回滚

已验收的 browser-only 构建位于 `dist/browser-only/`，其中包含 `SHA256SUMS`。受保护的标签会将多架构镜像发布到每个已配置的镜像仓库，使用 `browser-only-<版本>` 标签并用 Cosign 签名其 digest。稳定版本还会更新 `browser-only-latest`，预发布版本只保留版本标签。镜像不包含 Rust Web 服务器二进制。回滚时，用上一个已验证的构建替换已发布的静态目录或带前缀的镜像标签。浏览器保险库仍保存在同一 origin 下，因此回滚网站不会泄露或改写这些记录。
