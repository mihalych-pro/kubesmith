import { applyThemeToDocument } from "@/app/theme-runtime";

it("uses the scheme catalog returned by settings", () => {
  const root = document.createElement("html");
  const restore = applyThemeToDocument({
    theme: { value: "dark" },
    darkScheme: { value: "termix-test" },
    schemes: [{
      id: "termix-test", name: "Termix Test", source: "termix", mode: "dark",
      background: "#101010", foreground: "#fefefe", card: "#202020", sidebar: "#151515",
      primary: "#55aaff", primaryFg: "#101010", mutedFg: "#aaaaaa", border: "#454545",
      warning: "#ffcc44", destructive: "#ff5566", success: "#44dd88",
    }],
  }, root);
  expect(root.dataset.theme).toBe("termix-test");
  expect(root.style.getPropertyValue("--background")).toBe("#101010");
  expect(root.style.getPropertyValue("--shell-accent")).toBe("#55aaff");
  expect(root.classList.contains("dark")).toBe(true);
  restore();
  expect(root.dataset.theme).toBeUndefined();
  expect(root.style.getPropertyValue("--background")).toBe("");
});

it("falls back to the built-in light scheme when a saved id is unavailable", () => {
  const root = document.createElement("html");
  applyThemeToDocument({ theme: { value: "light" }, lightScheme: { value: "missing" }, schemes: [] }, root);
  expect(root.dataset.theme).toBe("kubesmith-light");
  expect(root.classList.contains("dark")).toBe(false);
});
