import { expect, test } from "@playwright/test";
import { detail } from "../src/test/cluster-fixtures";
import { diskFile, entry, records, snapshot } from "../src/test/workspace-fixtures";
import texts from "../src/generated/ui-texts.json" with { type: "json" };

test.use({ baseURL: process.env.KUBESMITH_URL });

for (const language of ["en", "ru", "es", "de", "zh"] as const) {
  test("opens the TLS repair form with desktop IPC in " + language, async ({ page }, info) => {
    const ui = texts[language];
    const file = diskFile("1", "config", { path: "~/.kube/config", errors: 2, warnings: 1 });
    const rows = ["prod", "dev", "k3d"].map((name, index) => entry(file.document, "cluster", index, name));
    file.document.entries.clusters = { kind: "available", rows };
    file.document.counts.clusters = rows.length;
    const fixture = snapshot(records(file, diskFile("2", "config.prod", { dirty: true, warnings: 2 }),
      diskFile("3", "config.staging"), diskFile("4", "k3d-local.yaml"),
      ...Array.from({ length: 7 }, (_, index) => diskFile(String(index + 5), "config.bak." + index, { backup: true }))),
    { language });
    const dev = detail(rows[1].id);
    dev.insecureSkipTlsVerify = { kind: "present", value: true };
    dev.certificateAuthorityData = { kind: "present", value: {
      count: 1, commonName: "dev-ca", notBefore: "1709251200", notAfter: "1803859200", expired: false,
    } };
    dev.diagnostics = [{ field: "insecure-skip-tls-verify", code: "tls-insecure-with-ca",
      severity: "error", message: ui["cluster-tls-conflict"].label, related: ["certificate-authority-data"] }];
    dev.extensions = [];
    dev.extraKeys = [];
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.name));
    page.on("console", (message) => { if (message.type() === "error") errors.push(message.type()); });
    await page.addInitScript(({ fixture, dev }) => {
      let closing = false;
      window.addEventListener("fixture-close", () => { closing = true; });
      Object.assign(window, {
        isTauri: true,
        __TAURI_INTERNALS__: {
          invoke(command: string) {
            switch (command) {
              case "app_info": return { name: "Kubesmith", version: "0.0.0" };
              case "workspace_snapshot": return fixture;
              case "workspace_changes": return { cursor: fixture.cursor, workspaceId: fixture.workspaceId, batches: [] };
              case "file_event": return { unix: true, event: null };
              case "cluster_detail": return dev;
              case "cluster_pick_ca": return null;
              case "cluster_draft": return closing;
              case "cluster_close": closing = false; return null;
              default: throw new Error("Unexpected command");
            }
          },
        },
      });
    }, { fixture, dev });
    await page.goto("/");
    await page.getByRole("button", { name: /dev/ }).click();
    const skip = page.getByRole("switch", { name: ui["Cluster.insecure-skip-tls-verify"].label });
    const apply = page.getByRole("button", { name: ui["cluster-apply"].label, exact: true });
    const repair = page.getByRole("button", { name: ui["cluster-disable-skip"].label, exact: true });
    const dialog = page.getByRole("dialog");
    await expect(skip).toBeChecked();
    for (const [width, height] of [[1920, 1200], [1024, 768]]) {
      await page.setViewportSize({ width, height });
      for (const colorScheme of ["light", "dark"] as const) {
        await page.emulateMedia({ colorScheme });
        const name = page.getByRole("textbox", { name: ui["NamedCluster.name"].label, exact: true });
        await name.focus();
        await page.keyboard.press("Tab");
        await expect(page.getByRole("textbox", { name: ui["Cluster.server"].label, exact: true })).toBeFocused();
        await page.keyboard.press("Tab");
        await page.keyboard.press("Tab");
        await expect(skip).toBeFocused();
        await expect(page.getByRole("tooltip")).toContainText(ui["Cluster.insecure-skip-tls-verify"].help);
        await expect(apply).toBeInViewport({ ratio: 1 });
        await page.screenshot({ animations: "disabled", path: info.outputPath(language + "-" + width + "-" + colorScheme + ".png") });
        await repair.click();
        await expect(dialog.getByRole("button", { name: ui["cluster-cancel"].label })).toBeFocused();
        await expect(dialog.getByRole("button", { name: ui["cluster-confirm"].label })).toBeInViewport({ ratio: 1 });
        await page.keyboard.press("Escape");
        await expect(repair).toBeFocused();
        await expect(skip).toBeChecked();
      }
    }
    await page.getByRole("button", { name: ui["cluster-ca-import"].label }).click();
    await expect(page.getByRole("button", { name: ui["cluster-ca-import"].label })).toBeFocused();
    await expect(page.getByText("dev-ca")).toBeVisible();
    await expect(apply).toBeDisabled();
    await page.setViewportSize({ width: 1280, height: 940 });
    await page.getByRole("textbox", { name: ui["NamedCluster.name"].label, exact: true }).fill("private");
    const proxy = page.getByRole("textbox", { name: ui["Cluster.proxy-url"].label, exact: true });
    await proxy.hover();
    await expect(page.getByRole("tooltip")).toContainText(ui["Cluster.proxy-url"].help);
    await page.evaluate(() => window.dispatchEvent(new Event("fixture-close")));
    await expect(dialog.getByRole("button", { name: ui["cluster-stay"].label })).toBeFocused();
    await expect(page.getByText(ui["Cluster.proxy-url"].help)).toHaveCount(0);
    await page.screenshot({ animations: "disabled", path: info.outputPath(language + "-quit.png") });
    await page.keyboard.press("Tab");
    await expect(page.getByRole("tooltip")).toContainText(ui["cluster-discard"].help);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("tooltip")).toHaveCount(0);
    await expect(dialog).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    expect(errors).toEqual([]);
  });
}
