/** Encrypted browser persistence for documents and settings. */
export interface BrowserVaultRecord {
  version: 1;
  salt: string;
  nonce: string;
  ciphertext: string;
}

const messages = {
  unavailable: "Browser storage is unavailable",
  quota: "Browser storage quota exceeded",
  locked: "Browser vault is locked",
  invalid: "Browser vault data is invalid",
  occupied: "The workspace contains open documents",
};

export class BrowserVaultError extends Error {
  constructor(readonly code: keyof typeof messages) {
    super(messages[code]);
    this.name = "BrowserVaultError";
  }
}

const databaseName = "kubesmith-browser-vault";
const storeName = "records";
const recordKey = "active";

function bytesToBase64(bytes: Uint8Array): string {
  let value = "";
  // Encode complete groups of three bytes to keep padding at the end.
  const chunk = 3 * 8192;
  for (let i = 0; i < bytes.length; i += chunk) {
    value += btoa(String.fromCharCode(...bytes.subarray(i, i + chunk)));
  }
  return value;
}

function base64ToBytes(value: string): Uint8Array {
  const binary = atob(value);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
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

async function readRecord<T>(read: (store: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const database = await openDatabase();
  return new Promise<T>((resolve, reject) => {
    const request = read(database.transaction(storeName, "readonly").objectStore(storeName));
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(new BrowserVaultError("unavailable"));
  }).finally(() => database.close());
}

async function writeRecord(record?: BrowserVaultRecord): Promise<void> {
  const database = await openDatabase();
  await new Promise<void>((resolve, reject) => {
    const transaction = database.transaction(storeName, "readwrite");
    const store = transaction.objectStore(storeName);
    const request = record ? store.put(record, recordKey) : store.delete(recordKey);
    transaction.oncomplete = () => resolve();
    transaction.onabort = () => {
      const error = transaction.error ?? request.error;
      reject(new BrowserVaultError(error?.name === "QuotaExceededError" ? "quota" : "unavailable"));
    };
  }).finally(() => database.close());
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

  async hasRecord(): Promise<boolean> {
    return await readRecord((store) => store.count(recordKey)) > 0;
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
      await writeRecord({ version: 1, salt: bytesToBase64(salt), nonce: bytesToBase64(nonce), ciphertext: bytesToBase64(ciphertext) });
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
      record = await readRecord((store) => store.get(recordKey) as IDBRequest<BrowserVaultRecord | undefined>);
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
    try {
      const value: unknown = JSON.parse(new TextDecoder().decode(plaintext));
      this.key = key;
      return value;
    } catch {
      throw new BrowserVaultError("invalid");
    }
  }

  lock(): void {
    this.key = undefined;
  }

  async delete(): Promise<void> {
    this.lock();
    try {
      await writeRecord();
    } catch (error) {
      if (error instanceof BrowserVaultError) throw error;
      throw new BrowserVaultError("unavailable");
    }
  }
}

export interface BrowserSettings {
  settingsToml?: string;
  language?: string;
  theme?: string;
  fontFamily?: string;
  fontSize?: number;
  [key: string]: unknown;
}

export function parseBrowserSettings(text: string, format: "yaml" | "toml"): BrowserSettings {
  const result: BrowserSettings = {};
  const separator = format === "yaml" ? ":" : "=";
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim() || line.trimStart().startsWith("#")) continue;
    const match = line.match(/^\s*([A-Za-z][\w.-]*)\s*([:=])\s*("(?:[^"\\]|\\.)*"|'[^']*'|[^'"#]+?)\s*(?:#.*)?$/);
    if (!match || match[2] !== separator || Object.hasOwn(result, match[1])) throw new BrowserVaultError("invalid");
    const [, key, , raw] = match;
    if (raw.startsWith('"')) result[key] = JSON.parse(raw) as string;
    else if (raw.startsWith("'")) result[key] = raw.slice(1, -1);
    else result[key] = raw === "true" ? true : raw === "false" ? false : /^\d+(?:\.\d+)?$/.test(raw) ? Number(raw) : raw;
  }
  return result;
}

export function formatBrowserSettings(settings: BrowserSettings, format: "yaml" | "toml"): string {
  const separator = format === "yaml" ? ": " : " = ";
  return Object.entries(settings).map(([key, value]) => `${key}${separator}${typeof value === "string" ? JSON.stringify(value) : String(value)}`).join("\n") + "\n";
}
