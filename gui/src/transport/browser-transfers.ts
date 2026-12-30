import type { BrowserStorage } from "@bindings/BrowserStorage";
import type { BrowserStorageReview } from "@bindings/BrowserStorageReview";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import type { BrowserDownloadArgs } from "@bindings/BrowserDownloadArgs";
import type { BrowserDownloadReview } from "@bindings/BrowserDownloadReview";
import type { BrowserUploadArgs } from "@bindings/BrowserUploadArgs";
import type { DocumentIdDto } from "@bindings/DocumentIdDto";
import { isAppError, TransferInterrupted, TransportError, type BrowserSelection, type BrowserTransfers } from "./transport";

export function documentId(value: unknown, workspaceId: string): DocumentIdDto {
  const id = value as Partial<DocumentIdDto> | null;
  if (id?.workspaceId !== workspaceId || typeof id.sequence !== "string" ||
      !/^(0|[1-9][0-9]{0,19})$/.test(id.sequence) || BigInt(id.sequence) > 18446744073709551615n) {
    throw new TransferInterrupted();
  }
  return { workspaceId, sequence: id.sequence };
}

function isJson(response: Response) {
  return response.headers.get("Content-Type")?.split(";")[0].trim() === "application/json";
}

async function json(response: Response) {
  if (!isJson(response) || response.headers.has("Content-Disposition")) throw new TransferInterrupted();
  try {
    return await response.json() as unknown;
  } catch {
    throw new TransferInterrupted();
  }
}

async function deliver(response: Response, signal: AbortSignal) {
  const disposition = response.headers.get("Content-Disposition") ?? "";
  const encoded = /^attachment; filename="config\.yaml"; filename\*=UTF-8''((?:[\w.~-]|%[\da-fA-F]{2})+)$/.exec(disposition)?.[1];
  if (!encoded || response.headers.get("Content-Type") !== "application/octet-stream" ||
      response.headers.has("Content-Range")) throw new TransferInterrupted();
  try {
    const name = decodeURIComponent(encoded);
    const blob = await response.blob();
    if (signal.aborted || String(blob.size) !== response.headers.get("Content-Length")) throw new TransferInterrupted();
    deliverFile(name, blob, signal);
  } catch {
    throw new TransferInterrupted();
  }
}

export function deliverFile(name: string, blob: Blob, signal: AbortSignal) {
  if (signal.aborted) throw new TransferInterrupted();
  try {
    if (!name.trim() || name === "." || name === ".." || /[/\\\p{Cc}\p{Bidi_Control}]/u.test(name)) throw new TransferInterrupted();
    const link = document.createElement("a");
    const url = URL.createObjectURL(blob);
    try {
      link.href = url;
      link.download = name;
      link.click();
    } finally {
      // Let the browser start the download before releasing the URL.
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    }
  } catch {
    throw new TransferInterrupted();
  }
}

export function pickBrowserFiles<T>(signal: AbortSignal, multiple: boolean, select: (files: FileList) => T): Promise<T | null> {
  return new Promise((resolve) => {
    if (signal.aborted) return resolve(null);
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = multiple;
    input.hidden = true;
    function finish() {
      resolve(!signal.aborted && input.files?.length ? select(input.files) : null);
      signal.removeEventListener("abort", finish);
      input.value = "";
      input.remove();
    }
    signal.addEventListener("abort", finish);
    input.addEventListener("change", finish);
    input.addEventListener("cancel", finish);
    document.body.append(input);
    input.click();
  });
}

export function createBrowserTransfers(fetchFn: typeof fetch, baseUrl: string): BrowserTransfers {
  async function request(route: string, data: object | undefined, signal: AbortSignal) {
    if (signal.aborted) throw new TransferInterrupted();
    let response: Response;
    try {
      const body = data instanceof FormData ? data : JSON.stringify(data);
      response = await fetchFn(baseUrl + "/api/workspace/" + route, {
        method: data ? "POST" : "GET", body, signal, redirect: "error", cache: "no-store",
        headers: typeof body === "string" ? { "Content-Type": "application/json" } : undefined,
      });
    } catch {
      throw new TransferInterrupted();
    }
    if (signal.aborted) throw new TransferInterrupted();
    if (response.status === 200) return response;
    const error = await json(response);
    if (!response.ok && isAppError(error)) throw new TransportError({ kind: error.kind, message: error.message });
    throw new TransferInterrupted();
  }

  async function metadata(route: string, data: object | undefined, signal: AbortSignal) {
    const value = await json(await request(route, data, signal));
    if (signal.aborted) throw new TransferInterrupted();
    return value;
  }

  return {
    async catalog(workspaceId, signal) {
      const storage = await metadata("storage", undefined, signal) as BrowserStorage | null;
      if (storage?.workspaceId !== workspaceId || typeof storage.writable !== "boolean" ||
          !Array.isArray(storage.folders) || !Array.isArray(storage.files) || !Array.isArray(storage.bindings)) {
        throw new TransferInterrupted();
      }
      const folders = new Set<string>();
      for (const folder of storage.folders) {
        if (typeof folder?.id !== "string" || !folder.id || typeof folder.label !== "string" || folders.has(folder.id)) {
          throw new TransferInterrupted();
        }
        folders.add(folder.id);
      }
      for (const file of storage.files) {
        if (typeof file?.id !== "string" || !file.id || !folders.has(file.folderId) ||
            typeof file.name !== "string" || typeof file.backup !== "boolean") throw new TransferInterrupted();
      }
      for (const binding of storage.bindings) {
        documentId(binding?.documentId, workspaceId);
        if (typeof binding.folderId !== "string" || !binding.folderId || typeof binding.name !== "string") throw new TransferInterrupted();
      }
      return storage;
    },
    async open(args, signal) {
      return documentId(await metadata("storage/open", args, signal), args.workspaceId);
    },
    async admitted(id, signal) {
      const snapshot = await metadata("snapshot", undefined, signal) as WorkspaceSnapshotDto | null;
      return admitted(snapshot, id);
    },
    async review(args, signal) {
      const result = await metadata("storage/review", args, signal) as BrowserStorageReview | null;
      if (typeof result?.reviewId !== "string" || !result.reviewId ||
          (result.suggestion !== null && typeof result.suggestion !== "string") ||
          !Number.isSafeInteger(result.errorCount) || result.errorCount < 0) throw new TransferInterrupted();
      return result;
    },
    async save(args, signal) {
      const id = documentId(await metadata("storage/save", args, signal), args.documentId.workspaceId);
      if (id.sequence !== args.documentId.sequence) throw new TransferInterrupted();
      return id;
    },
    ...browserSelection(async (file, metadata, signal) => {
      const data = new FormData();
      data.append("metadata", JSON.stringify(metadata));
      data.append("file", file, "upload.bin");
      return json(await request("upload", data, signal));
    }),
    async remove(args, signal) {
      const id = documentId(await json(await request("remove", args, signal)), args.documentId.workspaceId);
      if (id.sequence !== args.documentId.sequence) throw new TransferInterrupted();
      return id;
    },
    async download(args, signal) {
      const response = await request("download", args, signal);
      if (!isJson(response)) {
        await deliver(response, signal);
        return null;
      }
      return downloadReview(await json(response), args);
    },
  };
}

export function browserSelection(
  upload: (file: File, metadata: BrowserUploadArgs, signal: AbortSignal) => Promise<unknown>,
): Pick<BrowserTransfers, "pick" | "onDrop"> {
  function selection(list: FileList): BrowserSelection {
    const files: (File | undefined)[] = Array.from(list);
    const names = Array.from(list, (file) => file.name.replace(/[\p{Cc}\p{Bidi_Control}]/gu, "") || "config.yaml");
    return {
      names,
      release() { files.length = 0; },
      async upload(index, workspaceId, signal) {
        const file = files[index];
        if (!file || signal.aborted) throw new TransferInterrupted();
        files[index] = undefined;
        const metadata: BrowserUploadArgs = { workspaceId, displayName: names[index], acknowledgeShared: true };
        return documentId(await upload(file, metadata, signal), workspaceId);
      },
    };
  }

  return {
    pick(signal) {
      return pickBrowserFiles(signal, true, selection);
    },
    onDrop(receive) {
      function drag(event: DragEvent) {
        if (event.dataTransfer?.types.includes("Files")) event.preventDefault();
      }
      function drop(event: DragEvent) {
        const list = event.dataTransfer?.files;
        if (!list?.length) return;
        event.preventDefault();
        receive(selection(list));
      }
      window.addEventListener("dragover", drag);
      window.addEventListener("drop", drop);
      return () => {
        window.removeEventListener("dragover", drag);
        window.removeEventListener("drop", drop);
      };
    },
  };
}

export function admitted(snapshot: WorkspaceSnapshotDto | null, id: DocumentIdDto) {
  const item = snapshot?.documents?.find(({ id: key }) =>
    key.workspaceId === id.workspaceId && key.sequence === id.sequence);
  if (snapshot?.mode !== "browser" || snapshot.workspaceId !== id.workspaceId ||
      item?.origin.kind !== "uploaded" || typeof item.revision !== "string") throw new TransferInterrupted();
  return item;
}

export function downloadReview(value: unknown, args: BrowserDownloadArgs) {
  const review = value as Partial<BrowserDownloadReview> | null;
  if (review?.mode !== args.mode || review.revision !== args.revision || typeof review.errorCount !== "number" ||
      !Number.isSafeInteger(review.errorCount) || review.errorCount <= 0) throw new TransferInterrupted();
  const id = documentId(review.documentId, args.documentId.workspaceId);
  if (id.sequence !== args.documentId.sequence) throw new TransferInterrupted();
  return { documentId: id, revision: review.revision, mode: review.mode, errorCount: review.errorCount };
}
