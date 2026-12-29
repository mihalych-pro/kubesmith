import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { createEmptyHost } from "./browser-host";

const example = `apiVersion: v1
kind: Config
clusters:
- name: studio
  cluster: {server: https://studio.example.test}
- name: staging
  cluster: {server: https://staging.example.test}
users:
- name: alex
  user: {}
- name: sam
  user: {}
contexts:
- name: studio
  context: {cluster: studio, user: alex}
- name: review
  context: {cluster: studio, user: sam}
- name: staging
  context: {cluster: staging, user: alex}
current-context: studio
`;

async function openFile(page: Page, host: ReturnType<typeof createEmptyHost>, content: string) {
  mkdirSync(join(host.home, "mounted"));
  writeFileSync(join(host.home, "mounted", "review.yaml"), content);
  await page.goto(await host.start());
  await page.getByRole("button", { name: "review.yaml", exact: true }).click();
  await page.getByRole("button", { name: "Open from server", exact: true }).click();
}

for (const mode of ["dark", "light"] as const) {
  test(`uses the selected ${mode} scheme when the system prefers the opposite`, async ({ page }) => {
    const host = createEmptyHost();
    const dark = mode === "dark";
    const surface = dark ? "rgb(17, 17, 19)" : "rgb(250, 250, 250)";
    const background = dark ? "rgb(9, 9, 11)" : "rgb(255, 255, 255)";
    try {
      await page.emulateMedia({ colorScheme: dark ? "light" : "dark" });
      writeFileSync(host.settings, `[general]\nlanguage = "en"\n[appearance]\nmode = "${mode}"\n`);
      await openFile(page, host, example);
      await page.getByRole("tabpanel").getByRole("button", { name: /^studio/ }).click();
      await expect(page.locator("#name")).toHaveValue("studio");
      await expect(page.locator(".workspace-sidebar")).toHaveCSS("background-color", surface);
      await expect(page.locator(".workspace-shell")).toHaveCSS("background-color", background);
      await expect(page.locator("#name")).toHaveCSS("background-color", surface);
      const download = page.getByRole("button", { name: "Download", exact: true });
      await download.click();
      const dialog = page.getByRole("dialog");
      await expect(dialog).toHaveCSS("background-color", dark ? "rgb(24, 24, 27)" : "rgb(250, 250, 250)");
      await expect(dialog.getByRole("textbox")).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(download).toBeFocused();
    } finally {
      await host.dispose();
    }
  });
}

async function connections(page: Page) {
  return page.locator(".linker-canvas").evaluate((canvas) => {
    const nodes = [...canvas.querySelectorAll(".linker-node")];
    function endpoint(x: number, y: number, side: "left" | "right") {
      return nodes.findIndex((node) => {
        const rect = node.getBoundingClientRect();
        return Math.abs(x - rect[side]) < 1 && Math.abs(y - rect.top - rect.height / 2) < 1;
      });
    }
    return [...canvas.querySelectorAll(".linker-edge-line")].map((line) => {
      const rect = line.getBoundingClientRect();
      const start = line instanceof SVGGeometryElement ? line.getPointAtLength(0) : null;
      const end = line instanceof SVGGeometryElement ? line.getPointAtLength(line.getTotalLength()) : null;
      const downward = start && end && start.y < end.y;
      return [
        endpoint(rect.left, downward ? rect.top : rect.bottom, "right"),
        endpoint(rect.right, downward ? rect.bottom : rect.top, "left"),
      ].join("-");
    }).sort();
  });
}

test("connects each context to its resolved server and user after resize and scroll", async ({ page }) => {
  const host = createEmptyHost();
  try {
    writeFileSync(host.settings, '[general]\nlanguage = "en"\n');
    await openFile(page, host, example);
    await page.getByRole("tab", { name: "Linker" }).click();
    await expect(page.locator(".linker-node")).toHaveCount(7);
    const expected = ["0-2", "0-3", "1-4", "2-5", "3-6", "4-5"];
    await expect.poll(() => connections(page)).toEqual(expected);
    await page.setViewportSize({ width: 900, height: 480 });
    await page.locator(".linker-node").last().scrollIntoViewIfNeeded();
    await expect.poll(() => connections(page)).toEqual(expected);
  } finally {
    await host.dispose();
  }
});

test("uses wrapped rows without inventing endpoints for missing or duplicate names", async ({ page }) => {
  const host = createEmptyHost();
  try {
    writeFileSync(host.settings, '[general]\nlanguage = "en"\n');
    const longName = "studio".repeat(26);
    const content = example.replaceAll("studio", longName)
      .replace("contexts:", "- name: sam\n  user: {}\ncontexts:")
      .replace("cluster: staging, user: alex", "cluster: missing, user: alex");
    await page.setViewportSize({ width: 900, height: 480 });
    await openFile(page, host, content);
    await page.getByRole("tab", { name: "Linker" }).click();
    const nodes = page.locator(".linker-node");
    await expect(nodes).toHaveCount(8);
    await expect(nodes.nth(3)).toHaveCSS("border-style", "dashed");
    await expect(nodes.nth(4)).toHaveCSS("border-style", "dashed");
    const expected = ["0-2", "0-3", "2-5", "4-5"];
    await expect.poll(() => connections(page)).toEqual(expected);
    await nodes.last().scrollIntoViewIfNeeded();
    await expect(nodes.last()).toBeInViewport();
    await expect.poll(() => connections(page)).toEqual(expected);
    await page.setViewportSize({ width: 1640, height: 980 });
    await expect.poll(() => connections(page)).toEqual(expected);
  } finally {
    await host.dispose();
  }
});
