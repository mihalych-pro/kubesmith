import type { YamlHistoryDto } from "@bindings/YamlHistoryDto";
import type { YamlProblemsDto } from "@bindings/YamlProblemsDto";
import type { YamlReviewDto } from "@bindings/YamlReviewDto";
import type { YamlViewDto } from "@bindings/YamlViewDto";
import { diskFile } from "@/test/workspace-fixtures";
import { createHttpTransport } from "./http";
import { createTauriTransport } from "./tauri";
import { ClusterInterrupted, TransportError } from "./transport";

const { document } = diskFile("9007199254740993", "yaml");
const subject = { id: document.id, revision: document.revision };
const view: YamlViewDto = { subject, text: "apiVersion: v1\n", syntaxLine: null, syntaxColumn: null, syntaxMessage: null };
const problems: YamlProblemsDto = { subject, problems: [] };
const review: YamlReviewDto = { subject, digest: "digest", errorCount: 0, problems: [] };
const history: YamlHistoryDto = { subject, revision: document.revision, changed: false };

it("routes all YAML commands through HTTP and Tauri with the scoped subject", async () => {
  const replies = [view, problems, review, { revision: document.revision, changed: true }, { revision: document.revision, changed: true }, history, history];
  const invokeReplies = [...replies];
  const fetchReplies = [view];
  const commands: string[] = [];
  const invoke = vi.fn((command: string) => { commands.push(command); return Promise.resolve(invokeReplies.shift()); });
  const fetch = vi.fn<typeof globalThis.fetch>().mockImplementation(() => Promise.resolve(Response.json(fetchReplies.shift())));
  const desktop = createTauriTransport(invoke).yaml!;
  const browser = createHttpTransport(fetch, "https://example.invalid").yaml!;
  await expect(desktop.view({ subject })).resolves.toEqual(view);
  await expect(desktop.problems({ subject })).resolves.toEqual(problems);
  await expect(desktop.review({ subject, text: view.text, reviewDigest: null })).resolves.toEqual(review);
  await expect(desktop.apply({ subject, text: view.text, reviewDigest: null })).resolves.toEqual({ revision: document.revision, changed: true });
  await expect(desktop.quickFix({ subject, cluster: 0, fix: "server" })).resolves.toEqual({ revision: document.revision, changed: true });
  await expect(desktop.undo({ subject })).resolves.toEqual(history);
  await expect(desktop.redo({ subject })).resolves.toEqual(history);
  expect(commands).toEqual([
    "yaml_view", "yaml_problems", "yaml_review", "yaml_apply", "yaml_quick_fix", "yaml_undo", "yaml_redo",
  ]);
  await expect(browser.view({ subject })).resolves.toEqual(view);
  expect(fetch.mock.calls[0]?.[0]).toBe("https://example.invalid/api/workspace/yaml/view");
});

it("rejects replies for another revision and preserves structured errors", async () => {
  const invoke = vi.fn().mockResolvedValue({ ...view, subject: { ...subject, revision: "9007199254740994" } });
  await expect(createTauriTransport(invoke).yaml!.view({ subject })).rejects.toEqual(new ClusterInterrupted());
  const error = { kind: "invalid-input", message: "The document changed." } as const;
  const fetch = vi.fn().mockResolvedValue(Response.json(error, { status: 400 }));
  await expect(createHttpTransport(fetch).yaml!.apply({ subject, text: view.text, reviewDigest: null }))
    .rejects.toEqual(new TransportError(error));
  expect(invoke).toHaveBeenCalledOnce();
  expect(fetch).toHaveBeenCalledOnce();
});

it("keeps a review digest exact in the HTTP JSON request", async () => {
  const digest = "1844674407370955161";
  const fetch = vi.fn<typeof globalThis.fetch>().mockResolvedValue(Response.json({ revision: document.revision, changed: true }));
  await expect(createHttpTransport(fetch).yaml!.apply({ subject, text: view.text, reviewDigest: digest })).resolves.toEqual({
    revision: document.revision, changed: true,
  });
  expect(fetch.mock.calls[0]?.[1]?.body).toContain(`"reviewDigest":"${digest}"`);
});

it("validates the original subject and the new revision separately on undo", async () => {
  const result = { subject, revision: String(BigInt(subject.revision) + 1n), changed: true };
  const fetch = vi.fn<typeof globalThis.fetch>()
    .mockResolvedValueOnce(Response.json(result))
    .mockResolvedValueOnce(Response.json({ ...result, revision: subject.revision }))
    .mockResolvedValueOnce(Response.json({ ...result, subject: { ...subject, revision: result.revision } }));
  const browser = createHttpTransport(fetch).yaml!;
  await expect(browser.undo({ subject })).resolves.toEqual(result);
  await expect(browser.undo({ subject })).rejects.toThrow(ClusterInterrupted);
  await expect(browser.undo({ subject })).rejects.toThrow(ClusterInterrupted);
});
