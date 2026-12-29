// The phone's pairing, kept (the phone companion plan, §2.10, PH12; Task 6): its device id, its
// static key (a non-extractable WebCrypto key: IndexedDB keeps the CryptoKey object itself, never
// its bytes), the PC's public key and name. Nothing else: no workspace, no code, no secret. Unpair
// on the phone, or a handshake the PC refuses (Revoke), erases it.
//
// Task 0's spike: the user's browser says storage "may be cleared". Then this is gone, and the phone
// pairs again (seconds, with a new code from the PC); the PC lists the old device, to revoke.
import type { Bytes, KeyPair, Suite } from './noise';

export interface Pairing {
  v: 1;
  deviceId: string;
  suite: Suite;
  key: KeyPair;
  pcPublic: Bytes;
  pcName: string;
  pairedAt: number;
}

export interface PairingStore {
  /** Null: there is none. Rejects when it can't be read now, which is not the same. */
  load(): Promise<Pairing | null>;
  save(p: Pairing): Promise<void>;
  /** Rejects when it is still there. */
  clear(): Promise<void>;
  /** Whether a key of this kind comes back once kept (a trial one, erased at once). Safari on an iPhone
   *  makes X25519 keys and takes them, then reads them back as nothing (WebKit bugs 312279, 328001). */
  keeps(key: KeyPair): Promise<boolean>;
}

const DB = 'kaava-phone';
const STORE = 'pairing';
const KEY = 'pc';
const TRIAL = 'trial';

function request<T>(r: IDBRequest<T>): Promise<T> {
  return new Promise((ok, fail) => {
    r.onsuccess = () => ok(r.result);
    r.onerror = () => fail(r.error);
  });
}

function open(idb: IDBFactory): Promise<IDBDatabase> {
  const r = idb.open(DB, 1);
  r.onupgradeneeded = () => r.result.createObjectStore(STORE);
  return request(r);
}

const valid = (p: unknown): p is Pairing => {
  const o = p as Partial<Pairing> | null;
  return !!o && o.v === 1 && typeof o.deviceId === 'string' && (o.suite === 'x25519' || o.suite === 'p256') && o.pcPublic instanceof Uint8Array && !!o.key && o.key.privateKey instanceof CryptoKey;
};

/** iOS now and then loses the database for a moment as an app comes back: asked again before giving up. */
const TRIES = 3;
const TRY_MS = 150;

/** The pairing in this origin's IndexedDB (none, where there is no IndexedDB). */
export function indexedDbStore(idb: IDBFactory | undefined = globalThis.indexedDB): PairingStore {
  const once = async <T,>(mode: IDBTransactionMode, f: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> => {
    if (!idb) throw new Error('no IndexedDB');
    const db = await open(idb);
    try {
      const tx = db.transaction(STORE, mode);
      const over = new Promise<void>((ok, fail) => {
        tx.oncomplete = () => ok();
        tx.onabort = () => fail(tx.error);
      });
      const [got] = await Promise.all([request(f(tx.objectStore(STORE))), over]);
      return got;
    } finally {
      db.close();
    }
  };
  const withStore = async <T,>(mode: IDBTransactionMode, f: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> => {
    for (let n = 1; ; n += 1) {
      try {
        return await once(mode, f);
      } catch (e) {
        if (!idb || n >= TRIES) throw e;
        await new Promise((ok) => setTimeout(ok, TRY_MS));
      }
    }
  };
  return {
    load: async () => {
      if (!idb) return null;
      const p = await withStore('readonly', (s) => s.get(KEY));
      return valid(p) ? p : null;
    },
    save: async (p) => {
      await withStore('readwrite', (s) => s.put(p, KEY));
    },
    clear: async () => {
      if (idb) await withStore('readwrite', (s) => s.delete(KEY));
    },
    keeps: async (key) => {
      try {
        await withStore('readwrite', (s) => s.put({ key }, TRIAL));
        const got = (await withStore('readonly', (s) => s.get(TRIAL))) as { key?: Partial<KeyPair> } | null | undefined;
        return got?.key?.privateKey instanceof CryptoKey;
      } catch {
        return false;
      } finally {
        await withStore('readwrite', (s) => s.delete(TRIAL)).catch(() => {});
      }
    },
  };
}

/** In memory: the tests, and a browser without IndexedDB (then pairing lasts the page). */
export function memoryStore(): PairingStore & { value: Pairing | null } {
  const s = {
    value: null as Pairing | null,
    load: async () => s.value,
    save: async (p: Pairing) => {
      s.value = p;
    },
    clear: async () => {
      s.value = null;
    },
    keeps: async () => true,
  };
  return s;
}
