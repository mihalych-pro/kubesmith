/** Encrypted browser persistence for documents and settings. */
export interface BrowserVaultRecord {
  version: 1;
  salt: string;
  nonce: string;
  ciphertext: string;
}

export class BrowserVaultError extends Error {
  constructor(readonly code: "unavailable" | "quota" | "locked" | "invalid") {
    super(code === "quota" ? "Browser storage quota exceeded" : code === "unavailable" ? "Browser storage is unavailable" : code === "locked" ? "Browser vault is locked" : "Browser vault data is invalid");
    this.name = "BrowserVaultError";
  }
}

const databaseName = "kubesmith-browser-vault";
const storeName = "records";
const recordKey = "active";

function bytesToBase64(bytes: Uint8Array): string {
  let value = "";
  for (const byte of bytes) value += String.fromCharCode(byte);
  return btoa(value);
}

function base64ToBytes(value: string): Uint8Array {
  return Uint8Array.from(atob(value), (char) => char.charCodeAt(0));
}

function asBuffer(bytes: Uint8Array): ArrayBuffer {
  return bytes.slice().buffer;
}

function openDatabase(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    if (typeof indexedDB === "undefined") {
      reject(new BrowserVaultError("unavailable"));
      return;
    }
    const request = indexedDB.open(databaseName, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(storeName);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error?.name === "QuotaExceededError" ? new BrowserVaultError("quota") : new BrowserVaultError("unavailable"));
  });
}

async function getRecord(): Promise<BrowserVaultRecord | undefined> {
  const database = await openDatabase();
  return new Promise((resolve, reject) => {
    const request = database.transaction(storeName, "readonly").objectStore(storeName).get(recordKey);
    request.onsuccess = () => resolve(request.result as BrowserVaultRecord | undefined);
    request.onerror = () => reject(new BrowserVaultError("unavailable"));
  });
}

async function putRecord(record: BrowserVaultRecord): Promise<void> {
  const database = await openDatabase();
  await new Promise<void>((resolve, reject) => {
    const request = database.transaction(storeName, "readwrite").objectStore(storeName).put(record, recordKey);
    request.onsuccess = () => resolve();
    request.onerror = () => reject(request.error?.name === "QuotaExceededError" ? new BrowserVaultError("quota") : new BrowserVaultError("unavailable"));
  });
}

async function clearRecord(): Promise<void> {
  const database = await openDatabase();
  await new Promise<void>((resolve, reject) => {
    const request = database.transaction(storeName, "readwrite").objectStore(storeName).delete(recordKey);
    request.onsuccess = () => resolve();
    request.onerror = () => reject(new BrowserVaultError("unavailable"));
  });
}

async function deriveKey(passphrase: string, salt: Uint8Array): Promise<CryptoKey> {
  const material = await crypto.subtle.importKey("raw", new TextEncoder().encode(passphrase), "PBKDF2", false, ["deriveKey"]);
  return crypto.subtle.deriveKey(
    { name: "PBKDF2", salt: asBuffer(salt), iterations: 210_000, hash: "SHA-256" },
    material,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"],
  );
}

export class BrowserVault {
  private key?: CryptoKey;

  get unlocked(): boolean {
    return this.key !== undefined;
  }

  async save(value: unknown, passphrase: string): Promise<void> {
    if (typeof crypto === "undefined" || !crypto.subtle) throw new BrowserVaultError("unavailable");
    let salt: Uint8Array;
    let nonce: Uint8Array;
    let key: CryptoKey;
    let ciphertext: Uint8Array;
    try {
      salt = crypto.getRandomValues(new Uint8Array(16));
      nonce = crypto.getRandomValues(new Uint8Array(12));
      key = await deriveKey(passphrase, salt);
      const plaintext = new TextEncoder().encode(JSON.stringify(value));
      ciphertext = new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv: asBuffer(nonce) }, key, plaintext));
    } catch {
      throw new BrowserVaultError("unavailable");
    }
    try {
      await putRecord({ version: 1, salt: bytesToBase64(salt), nonce: bytesToBase64(nonce), ciphertext: bytesToBase64(ciphertext) });
    } catch (error) {
      if (error instanceof BrowserVaultError) throw error;
      throw new BrowserVaultError("unavailable");
    }
    this.key = key;
  }

  async unlock(passphrase: string): Promise<unknown> {
    if (typeof crypto === "undefined" || !crypto.subtle) throw new BrowserVaultError("unavailable");
    let record: BrowserVaultRecord | undefined;
    try {
      record = await getRecord();
    } catch (error) {
      if (error instanceof BrowserVaultError) throw error;
      throw new BrowserVaultError("unavailable");
    }
    if (!record || record.version !== 1) throw new BrowserVaultError("invalid");
    let key: CryptoKey;
    try {
      key = await deriveKey(passphrase, base64ToBytes(record.salt));
    } catch {
      throw new BrowserVaultError("unavailable");
    }
    let plaintext: ArrayBuffer;
    try {
      plaintext = await crypto.subtle.decrypt({ name: "AES-GCM", iv: asBuffer(base64ToBytes(record.nonce)) }, key, asBuffer(base64ToBytes(record.ciphertext)));
    } catch {
      throw new BrowserVaultError("locked");
    }
    this.key = key;
    return JSON.parse(new TextDecoder().decode(plaintext)) as unknown;
  }

  lock(): void {
    this.key = undefined;
  }

  async delete(): Promise<void> {
    this.lock();
    try {
      await clearRecord();
    } catch (error) {
      if (error instanceof BrowserVaultError) throw error;
      throw new BrowserVaultError("unavailable");
    }
  }
}

export interface BrowserSettings {
  language?: string;
  theme?: string;
  fontFamily?: string;
  fontSize?: number;
  [key: string]: unknown;
}

export function parseBrowserSettings(text: string, format: "yaml" | "toml"): BrowserSettings {
  const result: BrowserSettings = {};
  for (const line of text.split(/\r?\n/)) {
    const match = line.match(/^\s*([A-Za-z][\w.-]*)\s*[:=]\s*(.*?)\s*(?:#.*)?$/);
    if (!match) continue;
    const key = match[1];
    const raw = match[2].replace(/^['"]|['"]$/g, "");
    result[key] = raw === "true" ? true : raw === "false" ? false : /^\d+(?:\.\d+)?$/.test(raw) ? Number(raw) : raw;
  }
  if (!format) throw new Error("Unsupported settings format");
  return result;
}

export function formatBrowserSettings(settings: BrowserSettings, format: "yaml" | "toml"): string {
  const separator = format === "yaml" ? ": " : " = ";
  return Object.entries(settings).map(([key, value]) => `${key}${separator}${typeof value === "string" ? JSON.stringify(value) : String(value)}`).join("\n") + "\n";
}
