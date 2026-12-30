# Browser-only editor

The browser-only editor uses the shared Kubesmith shell and keeps kubeconfig documents and settings in the browser. It does not connect to a Kubesmith server after the page loads.

## Build and serve the offline editor

Run `task gui-browser-only-build` to write the site and `SHA256SUMS` to `dist/browser-only/`. Run `task browser-only-test` for the local transport and vault checks. Build the unprivileged static image with `task browser-only-docker-build`.

## Browser storage

Documents stay in memory by default. Enable the browser vault only when you want persistence. The vault encrypts records with Web Crypto before writing them to IndexedDB. The passphrase and key remain in memory. Losing the passphrase means the local records cannot be unlocked.

## Settings and export

Use **Import settings** and **Export settings** for YAML or TOML settings. These operations do not include kubeconfig data.

Select **Download with secrets** to save the complete active kubeconfig. Read the warning and confirm the download. The browser saves the file locally without sending it to a server. The file can contain tokens, passwords and private keys. Protect it like a password.

![Warning before a download with secrets](images/browser-download.png)

## Static image

The static image serves only the files in `dist/browser-only/`. It has no workspace server, file catalog or server storage controls. After the initial page load, block network requests to verify the offline guarantee.

## Release and rollback

The accepted browser-only artifact is `dist/browser-only/`, including its `SHA256SUMS` file. Protected version tags publish a multi-architecture image to each configured registry with the `browser-only-<version>` tag and sign its digest with Cosign. Stable tags also update `browser-only-latest`; prereleases keep only their version tag. The image contains no Rust web binary. Roll back by replacing the published static directory or prefixed image tag with the previous verified artifact. The browser vault keeps its records under the same origin, so a site rollback does not expose or rewrite those records.
