import { fireEvent } from "@testing-library/react";
import { createHttpTransport } from "./http";
import { TransferInterrupted, type BrowserSelection } from "./transport";

const workspaceId = "fixture";
const documentId = { workspaceId, sequence: "18446744073709551615" };
const args = { documentId, revision: "9007199254740993", mode: "redacted", filename: "团队.yaml", acknowledgement: null } as const;
const signal = new AbortController().signal;
const disposition = 'attachment; filename="config.yaml"; filename*=UTF-8\'\'' + encodeURIComponent(args.filename);
const headers = { "Content-Type": "application/octet-stream", "Content-Length": "3", "Content-Disposition": disposition };

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("releases a dismissed picker, cancelled drops and submitted files without repeating a POST", async () => {
  const fetch = vi.fn<typeof window.fetch>().mockResolvedValue(Response.json(documentId));
  const transfers = createHttpTransport(fetch).transfers!;
  const picker = transfers.pick(signal);
  fireEvent(document.querySelector("input")!, new Event("cancel"));
  expect(await picker).toBeNull();

  const selections: BrowserSelection[] = [];
  const stop = transfers.onDrop((files) => selections.push(files));
  const file = new File(["fictional"], "west  团队.yaml");
  expect(fireEvent.drop(window, { dataTransfer: { files: [file] } })).toBe(false);
  selections[0].release();
  await expect(selections[0].upload(0, workspaceId, signal)).rejects.toThrow(TransferInterrupted);
  fireEvent.drop(window, { dataTransfer: { files: [file] } });
  expect(fetch).not.toHaveBeenCalled();
  expect(selections[1].names).toEqual([file.name]);
  expect(await selections[1].upload(0, workspaceId, signal)).toEqual(documentId);
  await expect(selections[1].upload(0, workspaceId, signal)).rejects.toThrow(TransferInterrupted);
  expect(fetch).toHaveBeenCalledExactlyOnceWith("/api/workspace/upload", expect.objectContaining({ method: "POST" }));
  const body = fetch.mock.calls[0][1]!.body as FormData;
  expect([...body.keys()]).toEqual(["metadata", "file"]);
  expect(body.get("metadata")).toBe(JSON.stringify({ workspaceId, displayName: file.name, acknowledgeShared: true }));
  expect((body.get("file") as File).name).toBe("upload.bin");
  expect((body.get("file") as File).size).toBe(file.size);
  stop();
});

it("keeps revision strings exact on review and removal and never offers review JSON as a file", async () => {
  const review = { documentId, revision: args.revision, mode: args.mode, errorCount: 2 };
  const fetch = vi.fn<typeof window.fetch>().mockResolvedValueOnce(Response.json(review)).mockResolvedValueOnce(Response.json(documentId));
  const transfers = createHttpTransport(fetch).transfers!;
  const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  expect(await transfers.download(args, signal)).toEqual(review);
  expect(click).not.toHaveBeenCalled();
  const remove = { documentId, revision: args.revision, confirmForEveryone: true };
  expect(await transfers.remove(remove, signal)).toEqual(documentId);
  expect(fetch.mock.calls.map(([url, options]) => [url, options?.body])).toEqual([
    ["/api/workspace/download", JSON.stringify(args)], ["/api/workspace/remove", JSON.stringify(remove)],
  ]);
});

it("offers the complete attachment with its server name and releases the temporary URL", async () => {
  vi.useFakeTimers();
  const createObjectURL = vi.fn(() => "blob:temporary");
  const revokeObjectURL = vi.fn();
  vi.stubGlobal("URL", { createObjectURL, revokeObjectURL });
  const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  const transfers = createHttpTransport(vi.fn().mockResolvedValue(new Response("abc", { headers }))).transfers!;
  expect(await transfers.download({ ...args, filename: "unsafe/name" }, signal)).toBeNull();
  expect(click).toHaveBeenCalledOnce();
  expect(click.mock.contexts[0]).toMatchObject({ download: args.filename });
  expect(createObjectURL).toHaveBeenCalledWith(expect.objectContaining({ size: 3 }));
  vi.runAllTimers();
  expect(revokeObjectURL).toHaveBeenCalledExactlyOnceWith("blob:temporary");
});

it.each([
  new Response("fictional", { status: 500 }),
  new Response("abc", { headers, status: 206 }),
  new Response("abc", { headers: { ...headers, "Content-Type": "text/html" } }),
  new Response("abc", { headers: { ...headers, "Content-Disposition": "inline" } }),
  new Response("abc", { headers: { ...headers, "Content-Disposition": disposition + "%2fconfig" } }),
  new Response("ab", { headers }),
  new Response(new ReadableStream({ start(controller) { controller.error(new Error("fictional")); } }), { headers }),
  Response.json({ ...args, mode: "full", errorCount: 2 }),
  Response.json({ ...args, revision: "1", errorCount: 1 }),
])("rejects unexpected or interrupted replies without reflecting their contents (%#)", async (response) => {
  const createObjectURL = vi.fn();
  vi.stubGlobal("URL", { createObjectURL });
  const transfers = createHttpTransport(vi.fn().mockResolvedValue(response)).transfers!;
  await expect(transfers.download(args, signal)).rejects.toMatchObject({ message: "" });
  expect(createObjectURL).not.toHaveBeenCalled();
});

it("checks cancellation again after reading the response body", async () => {
  const createObjectURL = vi.fn();
  vi.stubGlobal("URL", { createObjectURL });
  const controller = new AbortController();
  const response = new Response("abc", { headers });
  const read = response.blob.bind(response);
  vi.spyOn(response, "blob").mockImplementation(() => {
    controller.abort();
    return read();
  });
  const transfers = createHttpTransport(vi.fn().mockResolvedValue(response)).transfers!;
  await expect(transfers.download(args, controller.signal)).rejects.toThrow(TransferInterrupted);
  expect(createObjectURL).not.toHaveBeenCalled();
});

it("submits only scoped storage identifiers and exact revisions", async () => {
  const folderId = "9007199254740993";
  const storage = {
    workspaceId, writable: true, folders: [{ id: folderId, label: "west" }], bindings: [],
    files: [{ id: "14", folderId, name: "test.yaml", backup: false }],
  };
  const open = { workspaceId, fileId: "14", acknowledgeShared: true };
  const review = { documentId, revision: args.revision, folderId, name: "copy.yaml" };
  const decision = { reviewId: "18446744073709551615", suggestion: "copy (2).yaml", errorCount: 2 };
  const save = { documentId, revision: args.revision, reviewId: decision.reviewId, replace: true, acknowledgedErrors: 2 };
  const fetch = vi.fn<typeof window.fetch>().mockResolvedValueOnce(Response.json(storage))
    .mockResolvedValueOnce(Response.json(documentId)).mockResolvedValueOnce(Response.json(decision))
    .mockResolvedValueOnce(Response.json(documentId));
  const transfers = createHttpTransport(fetch).transfers!;
  expect(await transfers.catalog(workspaceId, signal)).toEqual(storage);
  expect(await transfers.open(open, signal)).toEqual(documentId);
  expect(await transfers.review(review, signal)).toEqual(decision);
  expect(await transfers.save(save, signal)).toEqual(documentId);
  expect(fetch.mock.calls.map(([url, options]) => [url, options?.method, options?.body])).toEqual([
    ["/api/workspace/storage", "GET", undefined],
    ["/api/workspace/storage/open", "POST", JSON.stringify(open)],
    ["/api/workspace/storage/review", "POST", JSON.stringify(review)],
    ["/api/workspace/storage/save", "POST", JSON.stringify(save)],
  ]);
});

it("discards obsolete, rounded and cancelled storage replies", async () => {
  const fetch = vi.fn<typeof window.fetch>().mockResolvedValueOnce(Response.json({
    workspaceId: "previous", writable: true, folders: [], bindings: [], files: [],
  })).mockResolvedValueOnce(Response.json({ reviewId: 42, errorCount: 0, suggestion: null }))
    .mockResolvedValueOnce(Response.json({ ...documentId, sequence: "2" }));
  const transfers = createHttpTransport(fetch).transfers!;
  await expect(transfers.catalog(workspaceId, signal)).rejects.toThrow(TransferInterrupted);
  const review = { documentId, revision: args.revision, folderId: "1", name: "copy.yaml" };
  await expect(transfers.review(review, signal)).rejects.toThrow(TransferInterrupted);
  await expect(transfers.save({ documentId, revision: args.revision, reviewId: "42", replace: false, acknowledgedErrors: null },
    signal)).rejects.toThrow(TransferInterrupted);
  const controller = new AbortController();
  controller.abort();
  await expect(transfers.review(review, controller.signal)).rejects.toThrow(TransferInterrupted);
  expect(fetch).toHaveBeenCalledTimes(3);
});
