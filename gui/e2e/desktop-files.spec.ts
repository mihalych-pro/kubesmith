import { expect, test } from "@playwright/test";
import type { FileSubmitArgs } from "@bindings/FileSubmitArgs";
import desktopSettings from "../src-tauri/tauri.conf.json" with { type: "json" };
import texts from "../src/generated/ui-texts.json" with { type: "json" };
import { diskFile, records, snapshot } from "../src/test/workspace-fixtures";

test.use({ baseURL: process.env.KUBESMITH_URL });

test("the browser cannot invoke native file commands over HTTP", async ({ request }) => {
  for (const command of ["pick", "submit", "poll", "event", "reset"]) {
    const response = await request.get(`/api/file_${command}`);
    expect(response.status()).toBe(404);
    expect(await response.json()).toMatchObject({ kind: "not-found" });
  }
});

for (const [language, width, height, colorScheme] of [
  ["en", 1920, 1200, "light"],
  ["ru", 1024, 768, "light"],
  ["zh", 800, 600, "dark"],
  ["de", 800, 600, "light"],
  ["es", 1024, 768, "dark"],
] as const) {
  test(`desktop storage review at ${width} × ${height} in ${language}`, async ({ page }, info) => {
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ colorScheme });
    const dictionary = texts[language];
    const publication = snapshot(records(
      diskFile("1", "config", { path: "~/.kube/config" }),
      diskFile("2", "config.prod", { dirty: true, warnings: 2 }),
      diskFile("3", "config.staging"), diskFile("4", "k3d-local.yaml"),
      ...Array.from({ length: 7 }, (_, index) => diskFile(String(index + 5), `config.bak.${index + 1}`, { backup: true })),
    ), { language });
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("console", (message) => { if (message.type() === "error") errors.push(message.text()); });

    // Exercise the built UI and the real desktop adapter against a fictional IPC dispatcher.
    await page.addInitScript((fixture) => {
      let drop = true;
      let action: FileSubmitArgs["action"];
      Object.assign(window, {
        isTauri: true,
        __TAURI_INTERNALS__: {
          invoke(command: string, args: FileSubmitArgs) {
            switch (command) {
              case "app_info": return { name: "Kubesmith", version: "0.0.0" };
              case "workspace_snapshot": return fixture;
              case "workspace_changes": return { cursor: fixture.cursor, workspaceId: fixture.workspaceId, batches: [] };
              case "file_event": {
                const event = drop ? { kind: "drop", selection: { handle: "drop", paths: ["~/Downloads/kubeconfig-eu.yaml"] } } : null;
                drop = false;
                return { unix: true, event };
              }
              case "file_pick":
                return { handle: "output", paths: ["~/Downloads/shared  C.yaml"] };
              case "file_submit":
                action = args.action;
                return { workspaceId: fixture.workspaceId, ticket: "ticket" };
              case "file_poll":
                switch (action.kind) {
                  case "preview":
                    return {
                      kind: "preview", review: "review", folder: { handle: "home", paths: ["~/.kube"] },
                      files: [{
                        name: "kubeconfig-eu.yaml", path: "~/Downloads/kubeconfig-eu.yaml", class: { kind: "kubeconfig" },
                        counts: { clusters: 3, users: 4, contexts: 4 }, diagnostics: { errors: 0, warnings: 0 }, syntaxError: null,
                      }],
                    };
                  case "plan-copies":
                    return {
                      kind: "copies", plan: "plan", destinations: [{
                        kind: "destination", path: `~/.kube/${action.names[0] ?? "kubeconfig-eu (2).yaml"}`,
                        renamed: !action.names[0], errors: 0,
                      }],
                    };
                  case "save":
                    return {
                      kind: "comparison", decision: "decision", subject: action.subject,
                      path: "~/.kube/config", status: "different",
                      current: { errors: 0, warnings: 0 }, inspected: { errors: 0, warnings: 2 }, syntax: false,
                    };
                  case "export":
                    return { kind: "exported", subject: action.subject, path: "~/Downloads/shared  C.yaml" };
                  case "resolve":
                  case "cancel": return { kind: "cancelled" };
                }
            }
            throw new Error("Unexpected desktop command");
          },
        },
      });
    }, publication);
    const csp = desktopSettings.app.security.csp;
    await page.route("/", async (route) => {
      const response = await route.fetch();
      await route.fulfill({ response, headers: { ...response.headers(), "content-security-policy": csp } });
    });
    const response = await page.goto("/");
    expect(response?.headers()["content-security-policy"]).toBe(csp);
    const dialog = page.getByRole("dialog");
    const radios = dialog.getByRole("radio");
    await expect(radios).toHaveCount(3);
    await expect(radios.first()).toBeChecked();
    await expect(page.getByRole("tooltip")).toHaveCount(0);
    await page.keyboard.press("Tab");
    await expect(radios.first()).toBeFocused();
    await expect(page.getByRole("tooltip")).toBeVisible();
    await page.keyboard.press("ArrowDown");
    await expect(radios.nth(1)).toBeChecked();
    await radios.last().click();
    const name = dialog.getByRole("textbox", { name: dictionary["file-storage-name"].label });
    await expect(name).toHaveValue("kubeconfig-eu (2).yaml");
    const submit = dialog.getByRole("button", { name: dictionary["file-action-copy"].label });
    await expect(submit).toBeEnabled();
    await expect(submit).toBeInViewport({ ratio: 1 });
    await expect(dialog.getByText(dictionary["file-storage-collision"].help, { exact: true })).toBeVisible();
    await dialog.getByRole("heading", { name: /kubeconfig-eu/ }).click();
    await expect(page.getByRole("tooltip")).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("storage.png") });
    await name.fill("Team  West.yaml");
    await expect(dialog.getByText("~/.kube/Team  West.yaml", { exact: true })).toBeVisible();
    const literal = await dialog.getByText("~/.kube/Team  West.yaml", { exact: true }).evaluate((element) => {
      const selection = window.getSelection()!;
      selection.selectAllChildren(element);
      const text = selection.toString();
      selection.removeAllRanges();
      return text;
    });
    expect(literal).toBe("~/.kube/Team  West.yaml");
    await name.press("Tab");
    await expect(dialog.getByRole("button", { name: dictionary["file-action-cancel"].label })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole("searchbox")).toBeFocused();
    const save = page.getByRole("button", { name: dictionary["file-action-save"].label, exact: true });
    await save.focus();
    await page.keyboard.press("ControlOrMeta+s");
    const cancel = dialog.getByRole("button", { name: dictionary["file-action-cancel"].label });
    await expect(cancel).toBeFocused();
    await expect(page.getByRole("tooltip")).toHaveCount(0);
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Tab");
    await expect(cancel).toBeFocused();
    await expect(page.getByRole("tooltip")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(save).toBeFocused();
    const menu = page.getByRole("button", { name: dictionary["file-action-menu"].label });
    await menu.click();
    await page.getByRole("menuitem", { name: dictionary["file-action-export"].label }).click();
    await expect(page.getByText("~/Downloads/shared  C.yaml")).toBeVisible();
    await expect(menu).toBeFocused();
    await expect(page.getByRole("tooltip")).toHaveCount(0);
    await menu.hover();
    await expect(page.getByRole("tooltip")).toBeVisible();
    expect(errors).toEqual([]);
  });
}
