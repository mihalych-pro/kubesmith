import { fireEvent } from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";
import { config, loadBrowserCore, token, upload } from "./browser-core-fixture.test-helper";
import { createBrowserOnlyTransport } from "./browser-only";
import { TransferInterrupted, type BrowserSelection } from "./transport";

beforeAll(loadBrowserCore);
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const signal = new AbortController().signal;

it("admits duplicate file names separately and removes only the requested document", async () => {
  const transport = createBrowserOnlyTransport();
  const { workspaceId } = await transport.workspaceSnapshot();
  const dropped: BrowserSelection[] = [];
  const stop = transport.transfers.onDrop((files) => dropped.push(files));
  const file = new File([config], "west  coast.yaml");
  fireEvent.drop(window, { dataTransfer: { files: [file, file] } });
  stop();
  const [files] = dropped;
  const first = await files.upload(0, workspaceId, signal);
  const second = await files.upload(1, workspaceId, signal);
  expect(first).not.toEqual(second);
  const { documents } = await transport.workspaceSnapshot();
  expect(documents.map((item) => item.displayName)).toEqual(["west  coast.yaml", "west  coast (2).yaml"]);
  const remove = { documentId: first, revision: documents[0].revision, confirmForEveryone: true };
  await expect(transport.transfers.remove({ ...remove, revision: "99" }, signal)).rejects.toThrow();
  await transport.transfers.remove(remove, signal);
  expect((await transport.workspaceSnapshot()).documents.map(({ id }) => id)).toEqual([second]);
});

it("downloads a masked copy and the original as separate local attachments", async () => {
  const transport = createBrowserOnlyTransport();
  const { id, revision } = await upload(transport);
  const args = { documentId: id, revision, filename: "result.yaml", acknowledgement: null };
  vi.useFakeTimers();
  const createObjectURL = vi.fn<(blob: Blob) => string>().mockReturnValue("blob:local");
  const revokeObjectURL = vi.fn();
  vi.stubGlobal("URL", { createObjectURL, revokeObjectURL });
  const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  expect(await transport.transfers.download({ ...args, mode: "redacted" }, signal)).toBeNull();
  expect(await transport.transfers.download({ ...args, mode: "full" }, signal)).toBeNull();
  expect(click).toHaveBeenCalledTimes(2);
  expect(click.mock.contexts[1]).toMatchObject({ download: args.filename });
  const [[masked], [full]] = createObjectURL.mock.calls;
  const text = await masked.text();
  expect(text).toContain("test-user");
  expect(text).not.toContain(token);
  expect(await full.text()).toEqual(config);
  vi.runAllTimers();
  expect(revokeObjectURL).toHaveBeenCalledTimes(2);
});

it("keeps open documents on invalid UTF-8 input or interrupted delivery", async () => {
  const transport = createBrowserOnlyTransport();
  const { id, revision } = await upload(transport);
  const before = await transport.yaml.view({ subject: { id, revision } });
  const picker = transport.transfers.pick(signal);
  const file = new File([new Uint8Array([0xff])], "invalid.yaml");
  fireEvent.change(document.querySelector("input")!, { target: { files: [file] } });
  await expect((await picker)!.upload(0, id.workspaceId, signal)).rejects.toThrow(TransferInterrupted);
  vi.stubGlobal("URL", { createObjectURL() { throw new Error("interrupted"); } });
  await expect(transport.transfers.download({
    documentId: id, revision, filename: "result.yaml", mode: "full", acknowledgement: null,
  }, signal)).rejects.toThrow(TransferInterrupted);
  expect((await transport.workspaceSnapshot()).documents).toHaveLength(1);
  expect(await transport.yaml.view({ subject: { id, revision } })).toEqual(before);
});

it("requires the matching review before delivery and uses only the basename", async () => {
  const transport = createBrowserOnlyTransport();
  const { id, revision } = await upload(transport, config.replace("cluster: west", "cluster: missing"));
  const args = { documentId: id, revision, filename: "../west.yaml", mode: "full", acknowledgement: null } as const;
  vi.useFakeTimers();
  vi.stubGlobal("URL", { createObjectURL: () => "blob:local", revokeObjectURL: vi.fn() });
  const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  const review = await transport.transfers.download(args, signal);
  expect(review?.errorCount).toBeGreaterThan(0);
  await expect(transport.transfers.download({ ...args, mode: "redacted", acknowledgement: review }, signal)).rejects.toThrow();
  expect(click).not.toHaveBeenCalled();
  expect(await transport.transfers.download({ ...args, acknowledgement: review }, signal)).toBeNull();
  expect(click.mock.contexts[0]).toMatchObject({ download: "west.yaml" });
  vi.runAllTimers();
});
