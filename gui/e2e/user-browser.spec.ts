import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { createHost } from "./browser-host";
import texts from "../src/generated/ui-texts.json" with { type: "json" };

const part = (text: string) => Buffer.from(text).toString("base64url");
const token = [part('{"alg":"RS256","typ":"JWT","kid":"example"}'),
  part('{"iss":"https://issuer.example.invalid","sub":"dev-sa","aud":"example","iat":1793527200,"exp":1798711200}'),
  part("fictional")].join(".");
const original = `# fictional input
apiVersion: v1
kind: Config
clusters:
- name: dev
  cluster:
    server: https://dev.example.invalid
users:
- name: dev-sa
  user:
    token: ${token}
- name: dev-oidc
  user:
    exec:
      apiVersion: client.authentication.k8s.io/v1
      command: d8
      interactiveMode: IfAvailable
      args: [login, get-token, --client-secret=fictional, --scope=groups]
      env:
      - name: D8_TOKEN
        value: fictional-value
      - name: EXAMPLE
        value: public
- name: ci-bot
  user: {}
- name: legacy-admin
  user:
    username: example
    password: fictional-password
contexts:
- name: dev
  context: {cluster: dev, user: dev-sa}
current-context: dev
`;

function button(page: Page, name: string) {
  return page.getByRole("button", { name, exact: true });
}

function row(page: Page, name: string) {
  return page.getByRole("tabpanel").getByRole("button", { name: new RegExp("^" + name + "\\b") });
}

test("shares one Apply, rejects an old revision and undoes exact bytes", async ({ browser, page }) => {
  const host = createHost("en", true);
  const target = join(host.home, "mounted", "users.yaml");
  writeFileSync(target, original);
  const context = await browser.newContext();
  try {
    const peer = await context.newPage();
    const url = await host.start();
    await page.goto(url);
    await button(page, "users.yaml").click();
    await button(page, "Open from server").click();
    await peer.goto(url);
    for (const client of [page, peer]) {
      await client.getByRole("tab", { name: "Users" }).click();
      await row(client, "dev-sa").click();
      await expect(button(client, "Decode JWT")).toBeVisible();
    }
    await peer.getByLabel("User name", { exact: true }).fill("local-only");
    await page.getByLabel("User name", { exact: true }).fill("renamed");
    await page.getByLabel("Bearer token", { exact: true }).fill("new-token");
    await button(page, "Apply").click();
    await button(page, "Confirm").click();
    await expect(row(page, "renamed")).toHaveAttribute("aria-pressed", "true");
    await expect(peer.getByText("Outdated draft")).toBeVisible();
    await expect(peer.getByLabel("User name", { exact: true })).toHaveValue("local-only");
    await expect(button(peer, "Apply")).toBeDisabled();
    await expect(button(page, "Decode JWT")).toHaveCount(0);
    await button(page, "Undo").click();
    await expect(row(page, "dev-sa")).toBeVisible();
    await button(page, "Download").click();
    const download = page.waitForEvent("download");
    await page.getByRole("dialog").getByRole("button", { name: "Download", exact: true }).click();
    expect(readFileSync(await (await download).path(), "utf8")).toBe(original);
    expect(readFileSync(target, "utf8")).toBe(original);
  } finally {
    await context.close();
    await host.dispose();
  }
});

for (const language of ["en", "ru", "es", "de", "zh"] as const) {
  test("opens shared user forms and ordered JWT claims in " + language, async ({ page }, info) => {
    const host = createHost(language);
    const ui = texts[language];
    const action = (key: keyof typeof ui) => button(page, ui[key].label);
    const errors: string[] = [];
    page.on("pageerror", (e) => errors.push(e.name));
    page.on("console", (e) => { if (e.type() === "error") errors.push(e.type()); });
    try {
      writeFileSync(join(host.home, "mounted", "users.yaml"), original);
      await page.goto(await host.start());
      await button(page, "users.yaml").click();
      await action("web-server-open").click();
      await page.getByRole("tab", { name: ui["tab-users"].label, exact: true }).click();
      for (const [width, height] of [[1920, 1200], [1024, 768]]) {
        await page.setViewportSize({ width, height });
        for (const colorScheme of ["dark", "light"] as const) {
          const shot = async (name: string) => {
            await page.mouse.move(5, 5);
            await page.screenshot({ animations: "disabled", path: info.outputPath([language, width, colorScheme, name].join("-") + ".png") });
          };
          await page.emulateMedia({ colorScheme });
          await row(page, "dev-sa").click();
          await expect(action("cluster-apply")).toBeInViewport({ ratio: 1 });
          await action("user-jwt-open").click();
          const dialog = page.getByRole("dialog");
          await expect(dialog).toContainText(ui["user-jwt-unverified"].label);
          await expect(dialog).not.toContainText("dev-sa");
          await action("user-jwt-show-payload").click();
          await expect(dialog).toContainText("dev-sa");
          await shot("jwt");
          await action("user-jwt-json").click();
          await expect(dialog.locator("pre")).toContainText('"sub": "dev-sa"');
          await page.keyboard.press("Escape");
          await expect(action("user-jwt-open")).toBeFocused();
          await row(page, "dev-oidc").click();
          await expect(action("user-exec-preset")).toBeVisible();
          await expect(page.getByRole("tabpanel")).not.toContainText("fictional");
          await expect(action("cluster-apply")).toBeInViewport({ ratio: 1 });
          await action("user-exec-preset").click();
          await expect(page.getByRole("menuitem")).toHaveCount(8);
          await shot("preset");
          await page.keyboard.press("Escape");
          await expect(page.getByRole("menu")).toHaveCount(0);
          const input = page.locator("#argument-1");
          await input.focus();
          await page.keyboard.press("Alt+ArrowUp");
          await expect(page.locator("#argument-0")).toBeFocused();
          await expect(page.locator("#argument-0")).toHaveAttribute("type", "password");
          await shot("arguments");
          await action("cluster-cancel").click();
          await expect(page.locator("#argument-0")).toHaveValue("login");
        }
      }
      expect(errors).toEqual([]);
    } finally {
      await host.dispose();
    }
  });
}

test("inspects a deliberately selected file offline and remasks after closing", async ({ page }) => {
  const host = createHost();
  writeFileSync(join(host.home, "mounted", "users.yaml"), original);
  try {
    await page.addInitScript(() => {
      Object.defineProperty(navigator, "clipboard", { value: {
        writeText(text: string) {
          document.body.dataset.fixture = text === document.querySelector("[role=dialog] pre")?.textContent
            ? "copied" : "mismatch";
        },
      } });
    });
    await page.goto(await host.start());
    await button(page, "users.yaml").click();
    await button(page, "Open from server").click();
    await page.getByRole("tab", { name: "Users" }).click();
    await row(page, "ci-bot").click();
    await button(page, "Token").click();
    const requests: string[] = [];
    page.on("request", (request) => { if (request.method() !== "GET") requests.push(new URL(request.url()).pathname); });
    const picker = page.waitForEvent("filechooser");
    await button(page, "Choose token file").click();
    await (await picker).setFiles({ name: "selected", mimeType: "text/plain", buffer: Buffer.from(token) });
    await button(page, "Show payload").click();
    await expect(page.getByRole("dialog")).toContainText("dev-sa");
    await button(page, "Payload JSON").click();
    await expect(page.locator("pre")).toContainText('"sub": "dev-sa"');
    await expect(page.locator("body")).not.toHaveAttribute("data-fixture", "copied");
    await button(page, "Copy JSON").click();
    await expect(page.locator("body")).toHaveAttribute("data-fixture", "copied");
    await button(page, "Close").click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(button(page, "Choose token file")).toBeFocused();
    expect(requests).toEqual([]);
  } finally { await host.dispose(); }
});

test("reviews an editable preset and applies private exec row changes under the owner policy", async ({ page }) => {
  const host = createHost();
  const settings = join(host.home, "browser-host-settings.toml");
  writeFileSync(settings, readFileSync(settings, "utf8") + '\n[secrets]\nenv_patterns = ["*_TOKEN"]\n');
  writeFileSync(join(host.home, "mounted", "users.yaml"), original);
  try {
    await page.goto(await host.start());
    await button(page, "users.yaml").click();
    await button(page, "Open from server").click();
    await page.getByRole("tab", { name: "Users" }).click();
    await row(page, "dev-oidc").click();
    await expect(page.locator("#env-value-0")).toHaveAttribute("type", "password");
    await expect(page.locator("#env-value-1")).toHaveValue("public");
    await expect(page.locator(".user-preview")).not.toContainText("public");
    await button(page, "Preset").click();
    await page.getByRole("menuitem", { name: "GKE" }).click();
    await button(page, "Review preset changes").click();
    await expect(page.getByRole("dialog")).toContainText("gke-gcloud-auth-plugin");
    await button(page, "Confirm").click();
    await expect(page.locator("#exec-command")).toHaveValue("gke-gcloud-auth-plugin");
    await button(page, "Preset").click();
    await page.getByRole("menuitem", { name: "Custom" }).click();
    await expect(button(page, "Preset")).toContainText("Custom");
    await expect(page.locator("#exec-command")).toHaveValue("gke-gcloud-auth-plugin");
    await button(page, "Add argument").click();
    await page.locator("#argument-0").fill("literal  * $HOME");
    await page.getByRole("group", { name: "Arguments", exact: true }).getByRole("button", { name: "Secret" }).click();
    await button(page, "Add argument").click();
    await page.locator("#argument-1").fill("--token=fixture-only");
    await page.getByRole("group", { name: "Arguments", exact: true }).getByRole("button", { name: "Secret" }).nth(1).click();
    await expect(page.locator(".user-preview")).not.toContainText("--token=");
    await button(page, "Add variable").click();
    await page.locator("#env-name-0").fill("REGION");
    await page.locator("#env-value-0").fill("fictional-region");
    await expect(page.locator("#env-value-0")).toHaveAttribute("type", "password");
    await expect(page.locator(".user-preview")).not.toContainText("literal");
    await button(page, "Apply").click();
    await button(page, "Confirm").click();
    await expect(page.locator("#env-value-0")).toHaveAttribute("type", "text");
    await expect(page.locator("#env-value-0")).toHaveValue("fictional-region");
    await expect(page.locator("#argument-0")).toHaveValue("");
    await expect(page.locator(".user-preview")).not.toContainText("fictional-region");
    await expect(page.locator(".user-preview")).toContainText("--token=••••••••");
    await expect(page.locator(".user-preview")).not.toContainText(/literal|fixture-only/);
    await expect(page.getByText("--token=••••••••", { exact: true })).toBeVisible();
    await button(page, "Show value Arguments 2").click();
    await expect(page.locator("#argument-1")).toHaveValue("--token=fixture-only");
    await button(page, "Show value Arguments 1").click();
    await expect(page.locator("#argument-1")).toHaveValue("");
    await expect(page.locator("#argument-0")).toHaveValue("literal  * $HOME");
    await row(page, "ci-bot").click();
    await expect(page.locator("#argument-0")).toHaveCount(0);
  } finally { await host.dispose(); }
});

test("rejects a mismatched private key and inspects a pair imported on purpose", async ({ page }) => {
  const host = createHost();
  writeFileSync(join(host.home, "mounted", "users.yaml"), original);
  try {
    await page.goto(await host.start());
    await button(page, "users.yaml").click();
    await button(page, "Open from server").click();
    await page.getByRole("tab", { name: "Users" }).click();
    await row(page, "ci-bot").click();
    await button(page, "Client certificate").click();
    async function pick(label: string, file: string) {
      const picker = page.waitForEvent("filechooser");
      await button(page, label).click();
      await (await picker).setFiles(join("..", "crates", "kubesmith-core", "tests", "fixtures", "inspect", file));
      await expect(button(page, label)).toBeFocused();
    }
    await pick("Import certificate", "client-ed25519.pem");
    await pick("Import private key", "other-ed25519.pkcs8.key");
    await button(page, "Apply").click();
    await expect(page.getByRole("alert")).toContainText("Certificate and key do not match");
    await pick("Import private key", "client-ed25519.pkcs8.key");
    await button(page, "Apply").click();
    await button(page, "Inspect certificate and key").click();
    await expect(page.getByText("Certificate and key match")).toBeVisible();
    await expect(page.getByRole("tabpanel")).not.toContainText("PRIVATE KEY");
  } finally { await host.dispose(); }
});
