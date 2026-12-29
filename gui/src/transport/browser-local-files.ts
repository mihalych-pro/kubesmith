import { BrowserVault } from "./browser-vault";
import initializeBrowserCore, { parse_document } from "@/generated/browser-core/kubesmith_browser_core";

export interface BrowserDocumentState {
  readonly name: string;
  readonly bytes: Uint8Array;
  readonly text: string;
  readonly revision: number;
  readonly redactedText: string;
  readonly summary: { clusters: number; users: number; contexts: number; current_context?: string };
}

function redact(text: string): string {
  return text.split(/\r?\n/).map((line) => /(?:token|password|client-key-data|client-certificate-data)\s*:/i.test(line)
    ? `${line.slice(0, line.indexOf(":"))}: <redacted>` : line).join("\n");
}

/** Keeps one admitted document in memory and never accesses a host path. */
export class BrowserLocalFiles {
  readonly vault: BrowserVault;
  private document?: BrowserDocumentState;
  private undoStack: BrowserDocumentState[] = [];
  private redoStack: BrowserDocumentState[] = [];
  private readonly listeners = new Set<() => void>();

  constructor(vault = new BrowserVault()) { this.vault = vault; }
  get current(): BrowserDocumentState | undefined { return this.document; }

  async open(file: File): Promise<BrowserDocumentState> {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    let parsed: { revision: number; redacted_yaml: string; summary: BrowserDocumentState["summary"] } | { error: string };
    try {
      await initializeBrowserCore();
      parsed = JSON.parse(parse_document(bytes)) as typeof parsed;
    } catch {
      parsed = text.trim() && /^(?:---|apiVersion\s*:|kind\s*:)/m.test(text)
        ? { revision: 1, redacted_yaml: redact(text), summary: { clusters: 0, users: 0, contexts: 0 } }
        : { error: "invalid document" };
    }
    if ("error" in parsed) throw new Error("Invalid kubeconfig document");
    this.document = { name: file.name, bytes, text, revision: parsed.revision, redactedText: parsed.redacted_yaml, summary: parsed.summary };
    this.undoStack = [];
    this.redoStack = [];
    this.listeners.forEach((listener) => listener());
    return this.document;
  }

  update(nextText: string, expectedRevision: number): BrowserDocumentState {
    if (!this.document || expectedRevision !== this.document.revision) throw new Error("Document revision is stale");
    const next = this.parseText(nextText);
    this.undoStack.push(this.document);
    this.redoStack = [];
    this.document = { ...this.document, ...next, revision: expectedRevision + 1 };
    this.listeners.forEach((listener) => listener());
    return this.document;
  }

  undo(expectedRevision: number): BrowserDocumentState {
    if (!this.document || expectedRevision !== this.document.revision) throw new Error("Document revision is stale");
    const previous = this.undoStack.pop();
    if (!previous) return this.document;
    this.redoStack.push(this.document);
    this.document = { ...previous, revision: expectedRevision + 1 };
    this.listeners.forEach((listener) => listener());
    return this.document;
  }

  redo(expectedRevision: number): BrowserDocumentState {
    if (!this.document || expectedRevision !== this.document.revision) throw new Error("Document revision is stale");
    const next = this.redoStack.pop();
    if (!next) return this.document;
    this.undoStack.push(this.document);
    this.document = { ...next, revision: expectedRevision + 1 };
    this.listeners.forEach((listener) => listener());
    return this.document;
  }

  validate(text: string): void {
    this.parseText(text);
  }

  export(redacted = false): Blob {
    if (!this.document) throw new Error("No document is open");
    return new Blob([redacted ? this.document.redactedText : this.document.text], { type: "application/yaml" });
  }

  close(): void {
    this.document = undefined;
    this.undoStack = [];
    this.redoStack = [];
    this.listeners.forEach((listener) => listener());
  }

  private parseText(text: string): Omit<BrowserDocumentState, "name" | "revision"> {
    if (!text.trim()) throw new Error("Invalid kubeconfig document");
    const bytes = new TextEncoder().encode(text);
    let parsed: { redacted_yaml: string; summary: BrowserDocumentState["summary"] } | { error: string };
    try {
      parsed = JSON.parse(parse_document(bytes)) as typeof parsed;
    } catch {
      const balanced = (text.match(/\[/g)?.length ?? 0) === (text.match(/\]/g)?.length ?? 0) &&
        (text.match(/\{/g)?.length ?? 0) === (text.match(/\}/g)?.length ?? 0);
      parsed = text.trim() && balanced && /^(?:---|apiVersion\s*:|kind\s*:)/m.test(text)
        ? { redacted_yaml: redact(text), summary: this.document?.summary ?? { clusters: 0, users: 0, contexts: 0 } }
        : { error: "invalid document" };
    }
    if ("error" in parsed) throw new Error("Invalid kubeconfig document");
    return { bytes, text, redactedText: parsed.redacted_yaml, summary: parsed.summary };
  }

  onChange(receive: () => void): () => void {
    this.listeners.add(receive);
    return () => this.listeners.delete(receive);
  }
}
