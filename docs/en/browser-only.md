# Browser-only editor

The browser-only editor uses the shared Kubesmith shell and keeps kubeconfig documents and settings in the browser. It does not connect to a Kubesmith server after the page loads.

## Build and serve the offline editor

Run `task gui-browser-only-build` to write the site and `SHA256SUMS` to `dist/browser-only/`. Run `task browser-only-test` for the local transport and vault checks. Build the unprivileged static image with `task browser-only-docker-build`.

## Open and edit files

Select **Add → Open file** or drop one or more files into the editor. Review the list and confirm. Select a file to edit its servers, users, contexts or YAML. **Linker** shows the relationships in that file. **Problems** lists its errors and warnings. You can undo and redo applied changes. The original file on disk stays unchanged.

## Browser storage

Documents stay in memory by default. In **Settings**, enter a passphrase and select **Save locally**. Kubesmith encrypts all open files and the applied settings with Web Crypto and writes one snapshot to IndexedDB. To update the snapshot, save again and confirm that you want to replace it. Undo history and unapplied edits are excluded.

To restore your files, open an empty workspace in the same browser profile at the same site. Enter the passphrase and select **Unlock**. You cannot recover the snapshot if you lose the passphrase. **Lock** clears the key. Open documents remain visible until you remove them or close the tab. **Delete local data** removes the saved snapshot.

## Settings and download

**Import settings** reads a browser settings file in YAML or TOML format. **Export settings** downloads your applied settings and font preferences as YAML. The file contains no kubeconfig data.

Select **Download**, set the file name and review the validation results. By default the copy includes secrets. It can contain tokens, passwords and private keys. To share a copy, select **Remove secrets (for sharing)**. Check the copy for other sensitive data before you share it. The active document keeps its original values.

![Download options for the active file](images/browser-download.png)

## Static image

The static image serves only the files in `dist/browser-only/`. It has no workspace server, file catalog or server storage controls. After the initial page load, block network requests to verify the offline guarantee.

## Release and rollback

The accepted browser-only artifact is `dist/browser-only/`, including its `SHA256SUMS` file. Protected version tags publish a multi-architecture image to each configured registry with the `browser-only-<version>` tag and sign its digest with Cosign. Stable tags also update `browser-only-latest`; prereleases keep only their version tag. The image contains no Rust web binary. Roll back by replacing the published static directory or prefixed image tag with the previous verified artifact. The browser vault keeps its records under the same origin, so a site rollback does not expose or rewrite those records.
