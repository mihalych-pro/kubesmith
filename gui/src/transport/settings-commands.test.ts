import { settingsCommands } from "@/transport/settings-commands";

const response = {
  revision: "3",
  settings: {} as never,
  changes: [],
  preview: null,
};

describe("settings transport commands", () => {
  it("maps every operation to the shared command callback", async () => {
    const call = vi.fn().mockResolvedValue(response);
    const settings = settingsCommands(call);

    await settings.detail();
    await settings.set({
      revision: "3",
      key: "secret-arg-patterns",
      value: { kind: "list", value: ["--token"] },
    });
    await settings.reset({ revision: "3", key: "theme-mode" });
    await settings.revert({ revision: "3", key: "theme-mode" });
    await settings.preview({ revision: "3" });
    await settings.apply({ revision: "3" });
    await settings.cancel({ revision: "3" });
    await settings.reload({ revision: "3" });

    expect(call.mock.calls).toEqual([
      ["detail", undefined],
      ["set", { revision: "3", key: "secret-arg-patterns", value: { kind: "list", value: ["--token"] } }],
      ["reset", { revision: "3", key: "theme-mode" }],
      ["revert", { revision: "3", key: "theme-mode" }],
      ["preview", { revision: "3" }],
      ["apply", { revision: "3" }],
      ["cancel", { revision: "3" }],
      ["reload", { revision: "3" }],
    ]);
  });
});
