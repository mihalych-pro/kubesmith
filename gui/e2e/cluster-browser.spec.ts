import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { createHost } from "./browser-host";

const original = `# fictional connection
apiVersion: v1
kind: Config
clusters:
- name: prod
  cluster:
    server: https://api.prod.example.com:6443
- name: dev
  cluster:
    server: https://api.dev.example.com:6443
    disable-compression: false
    extra-property: private-fixture
- name: k3d
  cluster:
    server: https://k3d.example.com:6550
users:
- name: dev
  user: {}
contexts:
- name: dev
  context:
    cluster: dev
    user: dev
- name: dev-oidc
  context:
    cluster: dev
    user: dev
current-context: dev
`;

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const row = (page: Page, name: string) => page.getByRole("tabpanel").getByRole("button", { name: new RegExp("^" + name + "\\b") });
const clusterName = (page: Page) => page.getByRole("textbox", { name: "Cluster name", exact: true });

async function open(page: Page) {
  await button(page, "connections.yaml").click();
  await button(page, "Open from server").click();
  await row(page, "dev").click();
  await expect(clusterName(page)).toHaveValue("dev");
}

async function download(page: Page) {
  await button(page, "Download").click();
  const offered = page.waitForEvent("download");
  await page.getByRole("dialog").getByRole("button", { name: "Download", exact: true }).click();
  return readFileSync(await (await offered).path(), "utf8");
}

test("shares read-only memory edits, refuses a stale draft and restores exact bytes with one Undo", async ({ browser, page }, info) => {
  const host = createHost("en", true);
  const target = join(host.home, "mounted", "connections.yaml");
  writeFileSync(target, original);
  const context = await browser.newContext({ viewport: { width: 1024, height: 768 }, colorScheme: "dark" });
  try {
    const peer = await context.newPage();
    const url = await host.start();
    await Promise.all([page.goto(url), peer.goto(url)]);
    await open(page);
    await row(peer, "dev").click();
    await expect(peer.getByText("Shared edits and history")).toBeVisible();
    await expect(peer.getByText("dev-oidc")).toBeVisible();
    await expect(peer.locator("body")).not.toContainText("private-fixture");
    let peerEdits = 0;
    peer.on("request", (request) => { if (request.url().endsWith("/cluster/apply")) peerEdits++; });
    await clusterName(peer).fill("unpublished");
    await clusterName(page).fill("renamed");
    await page.getByRole("switch", { name: "Disable compression" }).click();
    await expect(row(peer, "dev")).toBeVisible();
    await expect(row(page, "dev")).toBeVisible();
    await expect(button(page, "Save to server…")).toHaveCount(0);
    await button(page, "Apply").click();
    await expect(row(page, "renamed")).toHaveAttribute("aria-pressed", "true");
    await expect(peer.getByText("Outdated draft")).toBeVisible();
    await expect(clusterName(peer)).toHaveValue("unpublished");
    await expect(button(peer, "Apply")).toBeDisabled();
    await peer.screenshot({ animations: "disabled", path: info.outputPath("stale.png") });
    await button(peer, "Reload settings").click();
    await expect(button(peer, "Stay")).toBeFocused();
    await button(peer, "Discard draft").click();
    await expect(clusterName(peer)).toHaveValue("renamed");
    expect(peerEdits).toBe(0);
    const changed = await download(page);
    expect(changed.match(/cluster: renamed/g)).toHaveLength(2);
    expect(changed).toContain("disable-compression: true");
    expect(changed).toContain("extra-property: private-fixture");
    await button(peer, "Undo").click();
    await expect(row(page, "dev")).toBeVisible();
    expect(await download(page)).toBe(original);
    await button(page, "Redo").click();
    await expect(row(peer, "renamed")).toBeVisible();
    expect(await download(peer)).toBe(changed);
    expect(readFileSync(target, "utf8")).toBe(original);
  } finally {
    await context.close();
    await host.dispose();
  }
});

test("reconciles an accepted Apply after a lost reply and keeps a bound copy off the save path", async ({ page }) => {
  const host = createHost();
  const target = join(host.home, "mounted", "connections.yaml");
  writeFileSync(target, original);
  try {
    let calls = 0;
    await page.route("**/api/workspace/cluster/apply", async (route) => {
      calls++;
      const committed = await route.fetch();
      expect(committed.ok()).toBe(true);
      await route.abort();
    });
    await page.goto(await host.start());
    await open(page);
    await clusterName(page).fill("renamed");
    await button(page, "Apply").click();
    await expect(page.getByText("Action outcome unknown")).toBeVisible();
    await expect(clusterName(page)).toHaveValue("renamed");
    await expect(button(page, "Apply")).toBeDisabled();
    await expect(button(page, "Save to server…")).toHaveCount(0);
    expect(await download(page)).toContain("name: renamed");
    expect(readFileSync(target, "utf8")).toBe(original);
    expect(calls).toBe(1);
  } finally {
    await host.dispose();
  }
});

test("reads only the selected CA locally and stages it until explicit Apply", async ({ page }) => {
  const host = createHost();
  const target = join(host.home, "mounted", "connections.yaml");
  writeFileSync(target, original);
  const contents = readFileSync(new URL("../../crates/kubesmith-core/tests/fixtures/inspect/ca.pem", import.meta.url));
  try {
    await page.goto(await host.start());
    await open(page);
    let submitted = 0;
    let sentPath = false;
    page.on("request", (request) => {
      if (!request.url().endsWith("/cluster/apply")) return;
      submitted++;
      if (request.postData()?.includes("fictional-client-file")) sentPath = true;
    });
    const picker = page.waitForEvent("filechooser");
    await button(page, "Import PEM").click();
    await (await picker).setFiles({ name: "fictional-client-file.pem", mimeType: "text/plain", buffer: contents });
    await expect(page.getByText("Apply sends the certificates to the server")).toBeVisible();
    await expect(page.locator("body")).not.toContainText("BEGIN CERTIFICATE");
    expect(submitted).toBe(0);
    await button(page, "Apply").click();
    await expect(page.getByText("Certificates · 1")).toBeVisible();
    const result = await download(page);
    expect(result).toContain(contents.toString("base64"));
    expect(submitted).toBe(1);
    expect(sentPath).toBe(false);
    expect(readFileSync(target, "utf8")).toBe(original);
  } finally {
    await host.dispose();
  }
});

test("repairs an imported TLS conflict as one change and keeps protected values", async ({ page }) => {
  const host = createHost();
  const target = join(host.home, "mounted", "connections.yaml");
  const source = original.replace("    disable-compression: false", [
    "    insecure-skip-tls-verify: true",
    "    certificate-authority: stored-ca.crt",
    "    proxy-url: https://proxy.example.invalid/?fictional-query",
  ].join("\n"));
  writeFileSync(target, source);
  try {
    await page.goto(await host.start());
    await open(page);
    const dialog = page.getByRole("dialog");
    const toggle = page.getByRole("switch", { name: "Skip TLS verification" });
    await expect(toggle).toBeChecked();
    await expect(page.getByText("Hidden value")).toBeVisible();
    await expect(page.locator("body")).not.toContainText("fictional-query");
    await button(page, "Enable TLS verification").click();
    await dialog.getByRole("button", { name: "Confirm" }).click();
    await expect(toggle).not.toBeChecked();
    await button(page, "Apply").click();
    await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
    await button(page, "Confirm").click();
    await expect(button(page, "Undo")).toBeEnabled();
    await expect(toggle).not.toBeChecked();
    expect(await download(page)).toContain("fictional-query");
    await button(page, "Undo").click();
    await expect(button(page, "Redo")).toBeEnabled();
    await row(page, "dev").click();
    await expect(toggle).toBeChecked();
    await button(page, "Remove CA").click();
    await dialog.getByRole("button", { name: "Confirm" }).click();
    await button(page, "Apply").click();
    await button(page, "Confirm").click();
    await expect(page.getByText("TLS verification skipped")).toBeVisible();
    expect(await download(page)).not.toContain("stored-ca.crt");
    expect(readFileSync(target, "utf8")).toBe(source);
  } finally {
    await host.dispose();
  }
});

test("creates a server from an absent list only after a valid Apply", async ({ page }) => {
  const host = createHost();
  const target = join(host.home, "mounted", "connections.yaml");
  const source = "apiVersion: v1\nkind: Config\n";
  writeFileSync(target, source);
  try {
    await page.goto(await host.start());
    await button(page, "connections.yaml").click();
    await button(page, "Open from server").click();
    await button(page, "Add server").click();
    await expect(clusterName(page)).toBeFocused();
    await clusterName(page).fill("standalone");
    const server = page.locator("input#server");
    await server.fill("bare.example:6443");
    await button(page, "Apply").click();
    await expect(server).toBeFocused();
    await expect(row(page, "standalone")).toHaveCount(0);
    await server.fill("https://standalone.example:6443");
    await button(page, "Apply").click();
    await expect(row(page, "standalone")).toHaveAttribute("aria-pressed", "true");
    await expect(server).toHaveValue("https://standalone.example:6443");
    await button(page, "Undo").click();
    await expect(row(page, "standalone")).toHaveCount(0);
    expect(await download(page)).toBe(source);
    expect(readFileSync(target, "utf8")).toBe(source);
  } finally {
    await host.dispose();
  }
});
