import { writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, test } from "@playwright/test";
import texts from "../src/generated/ui-texts.json" with { type: "json" };
import { createEmptyHost } from "./browser-host";

test.skip(process.env.DOCS_SCREENSHOTS !== "1", "Documentation screenshot task only");

const example = `apiVersion: v1
kind: Config
clusters:
- name: studio
  cluster:
    server: https://studio.example.test
users:
- name: alex
  user: {}
contexts:
- name: studio
  context:
    cluster: studio
    user: alex
    namespace: demo
current-context: studio
`;

for (const language of ["en", "ru", "es", "de", "zh"] as const) {
  test("captures the web workspace in " + language, async ({ page }) => {
    const host = createEmptyHost();
    const ui = texts[language];
    try {
      writeFileSync(host.settings, `[general]\nlanguage = "${language}"\n[appearance]\nmode = "light"\n`);
      await page.goto(await host.start());
      await expect(page.getByRole("button", { name: ui["action-add"].label, exact: true })).toBeVisible();
      await page.evaluate((yaml) => {
        const files = new DataTransfer();
        files.items.add(new File([yaml], "demo.yaml", { type: "application/yaml" }));
        window.dispatchEvent(new DragEvent("drop", { dataTransfer: files, cancelable: true }));
      }, example);
      await page.getByRole("dialog").getByRole("button", { name: ui["web-upload"].label, exact: true }).click();
      await page.getByRole("button", { name: ui["action-close"].label, exact: true }).click();
      await page.getByRole("tabpanel").getByRole("button", { name: /^studio\b/ }).click();
      await expect(page.getByRole("textbox", { name: ui["NamedCluster.name"].label, exact: true })).toHaveValue("studio");
      await expect(page.getByRole("tab", { name: ui["tab-servers"].label, selected: true })).toBeVisible();
      await page.mouse.move(0, 0);
      await page.evaluate(() => document.fonts.ready);
      await page.screenshot({ path: resolve("..", "docs", language, "images", "web-ui.png"), animations: "disabled" });
    } finally {
      await host.dispose();
    }
  });
}
