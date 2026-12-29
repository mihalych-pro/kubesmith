import { readFileSync } from "node:fs";
import { expect, type Page, test } from "@playwright/test";
import type { AppInfo } from "../../crates/kubesmith-app/bindings/AppInfo";

// The `webServer` step of `playwright.config.ts` reads this address from the output of kubesmith.
test.use({ baseURL: process.env.KUBESMITH_URL });

/** The Content-Security-Policy of the desktop app, as `tauri.conf.json` sets it. */
function tauriCsp(): string {
  const path = new URL("../src-tauri/tauri.conf.json", import.meta.url);
  const config = JSON.parse(readFileSync(path, "utf8")) as { app: { security: { csp: string } } };
  return config.app.security.csp;
}

/**
 * Records console errors, uncaught page errors, failed requests, error responses
 * and CSP violations of `page`. Call it before the first navigation.
 * The returned list grows while the page runs.
 */
async function watchProblems(page: Page): Promise<string[]> {
  const problems: string[] = [];
  page.on("console", (message) => {
    if (message.type() === "error") {
      problems.push(`console error: ${message.text()}`);
    }
  });
  page.on("pageerror", (error) => problems.push(`page error: ${error.message}`));
  page.on("requestfailed", (request) => {
    problems.push(`request failed: ${request.url()} ${request.failure()?.errorText ?? ""}`);
  });
  page.on("response", (response) => {
    if (response.status() >= 400) {
      problems.push(`response ${response.status()}: ${response.url()}`);
    }
  });
  await page.exposeFunction("reportCspViolation", (text: string) => {
    problems.push(`CSP violation: ${text}`);
  });
  await page.addInitScript(() => {
    document.addEventListener("securitypolicyviolation", (event) => {
      const report = (window as unknown as { reportCspViolation: (text: string) => void })
        .reportCspViolation;
      report(`${event.effectiveDirective} blocked ${event.blockedURI}`);
    });
  });
  return problems;
}

/** The version that `/api/app-info` of the same server returns. */
async function serverVersion(page: Page): Promise<string> {
  const response = await page.request.get("/api/app-info");
  expect(response.ok()).toBe(true);
  const info = (await response.json()) as AppInfo;
  expect(info.version).not.toBe("");
  return info.version;
}

/**
 * Checks that the page loaded its module script and its stylesheet from `/assets/`
 * and that the browser applied the stylesheet.
 */
async function expectScriptAndStylesheetLoaded(page: Page): Promise<void> {
  const loaded = await page.evaluate(() => ({
    scripts: [...document.querySelectorAll<HTMLScriptElement>('script[type="module"][src]')].map(
      (script) => new URL(script.src).pathname,
    ),
    stylesheets: [...document.styleSheets].map((sheet) => ({
      path: sheet.href === null ? null : new URL(sheet.href).pathname,
      rules: sheet.cssRules.length,
    })),
  }));
  expect(loaded.scripts).toHaveLength(1);
  expect(loaded.scripts[0]).toMatch(/^\/assets\/.+\.js$/);
  expect(loaded.stylesheets).toHaveLength(1);
  expect(loaded.stylesheets[0].path).toMatch(/^\/assets\/.+\.css$/);
  expect(loaded.stylesheets[0].rules).toBeGreaterThan(0);
}

/** Checks that the app shows its name and `version`. Only the app script can render them. */
async function expectNameAndVersion(page: Page, version: string): Promise<void> {
  await expect(page.getByRole("heading", { level: 1, name: "Kubesmith" })).toBeVisible();
  await expect(page.getByText(version, { exact: true })).toBeVisible();
}

test("serves the titled page without a CSP header and loads its script and stylesheet", async ({
  page,
}) => {
  const problems = await watchProblems(page);
  const version = await serverVersion(page);

  const response = await page.goto("/");

  expect(response?.status()).toBe(200);
  expect(response?.headers()["content-security-policy"]).toBeUndefined();
  await expect(page).toHaveTitle("Kubesmith");
  await expectNameAndVersion(page, version);
  await expect(page.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
  await expectScriptAndStylesheetLoaded(page);
  expect(problems).toEqual([]);
});

test("runs under the CSP of the desktop app with no violation", async ({ page }) => {
  const csp = tauriCsp();
  const problems = await watchProblems(page);
  const version = await serverVersion(page);
  // Add the CSP of the desktop app to the response of the page, as the Tauri webview does.
  await page.route("/", async (route) => {
    const response = await route.fetch();
    await route.fulfill({
      response,
      headers: { ...response.headers(), "content-security-policy": csp },
    });
  });

  const response = await page.goto("/");

  expect(response?.headers()["content-security-policy"]).toBe(csp);
  await expectNameAndVersion(page, version);
  await expectScriptAndStylesheetLoaded(page);
  expect(problems).toEqual([]);
});
