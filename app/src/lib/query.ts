import { useCallback, useEffect, useRef, useSyncExternalStore } from "react";
import { AppError } from "./ipc";

/**
 * Tiny stale-while-revalidate cache: returning to a screen shows the last
 * snapshot instantly while a fresh one loads. Keys are invalidated after
 * tasks that change system state.
 *
 * Concurrency model (deliberately small):
 * - A key denotes one stable data source and fetcher contract. Components
 *   sharing a key must pass equivalent fetchers (e.g. the same `api.*` call);
 *   differing fetchers under one key are outside this contract.
 * - Mount/key-change loads are de-duplicated: while a request for a key is in
 *   flight, another mount of the same key shares that request.
 * - Explicit `refresh()` and `invalidate()` force a genuinely fresh request
 *   even if one is already in flight. Every started request carries a unique
 *   generation token stored on its cache entry; only the latest generation
 *   may write its result. A superseded (or pre-reset) request that settles
 *   later is ignored, so stale data can never overwrite newer data.
 * - A fetcher stays registered only while at least one component subscribes
 *   to its key. Dynamic keys (e.g. `projects:details:<path>`) are removed
 *   from the registry when their last subscriber unmounts/unsubscribes, so
 *   `invalidate()` never refetches obsolete keys or stale closures. Cached
 *   data is retained for stale-while-revalidate on return to a screen.
 */
interface Entry<T> {
  data?: T;
  error?: AppError;
  loading: boolean;
  updatedAt?: number;
  promise?: Promise<void>;
  /** Identity of the latest started request; older generations are stale. */
  generation?: object;
}

const cache = new Map<string, Entry<unknown>>();
const subscribers = new Map<string, Set<() => void>>();
const fetchers = new Map<string, () => Promise<unknown>>();

function notify(key: string) {
  subscribers.get(key)?.forEach((fn) => fn());
}

function load(key: string, force = false): Promise<void> {
  const fetcher = fetchers.get(key);
  if (!fetcher) return Promise.resolve();
  const entry = cache.get(key) as Entry<unknown> | undefined;
  if (!force && entry?.promise) return entry.promise;

  const generation = {};
  let finish!: () => void;
  const promise = new Promise<void>((resolve) => {
    finish = resolve;
  });
  // Publish the loading entry (with the new generation) before calling the
  // fetcher, so even a synchronously-throwing fetcher is attributable to
  // this generation. Existing data is preserved (stale-while-revalidate).
  cache.set(key, { ...entry, loading: true, error: undefined, promise, generation });
  notify(key);
  void (async () => {
    try {
      const data = await fetcher();
      if (cache.get(key)?.generation !== generation) return;
      cache.set(key, { data, loading: false, updatedAt: Date.now() });
      notify(key);
    } catch (err) {
      const current = cache.get(key) as Entry<unknown> | undefined;
      if (current?.generation !== generation) return;
      // Preserve previously cached data alongside the new error.
      cache.set(key, { ...current, error: AppError.from(err), loading: false, promise: undefined, generation: undefined });
      notify(key);
    } finally {
      finish();
    }
  })();
  return promise;
}

/**
 * Refetch every registered query whose key starts with one of `prefixes`.
 * Forces a fresh request per matching key, even if one is already in flight;
 * superseded in-flight results are discarded by generation.
 */
export function invalidate(...prefixes: string[]) {
  for (const key of [...fetchers.keys()]) {
    if (prefixes.some((p) => key === p || key.startsWith(`${p}:`))) void load(key, true);
  }
}

/**
 * Clear all cached data and fetcher registrations, and notify subscribers so
 * mounted components re-render against the empty cache. Requests started
 * before the reset hold a generation token that no longer matches any entry,
 * so they cannot repopulate the cache when they eventually settle. Reset
 * does not itself refetch: remounting, `refresh()`, or `invalidate()` after
 * the resulting re-render (which re-registers fetchers) starts fresh loads.
 */
export function resetQueryCache() {
  cache.clear();
  fetchers.clear();
  for (const key of [...subscribers.keys()]) notify(key);
}

export interface QueryResult<T> {
  data: T | undefined;
  error: AppError | undefined;
  /** True only when there is no data yet. */
  loading: boolean;
  /** True while refreshing data that is already shown. */
  refreshing: boolean;
  updatedAt: number | undefined;
  refresh: () => Promise<void>;
}

export function useQuery<T>(key: string, fetcher: () => Promise<T>): QueryResult<T> {
  const fetcherRef = useRef(fetcher);
  fetcherRef.current = fetcher;
  fetchers.set(key, () => fetcherRef.current());

  const subscribe = useCallback(
    (cb: () => void) => {
      // (Re)register on subscribe as well as render: StrictMode's simulated
      // remount resubscribes without re-rendering, and the fetcher lifetime
      // should track the subscription exactly.
      fetchers.set(key, () => fetcherRef.current());
      if (!subscribers.has(key)) subscribers.set(key, new Set());
      subscribers.get(key)!.add(cb);
      return () => {
        const set = subscribers.get(key);
        if (!set) return;
        set.delete(cb);
        if (set.size === 0) {
          subscribers.delete(key);
          // Last subscriber for this key: drop the live fetcher closure so
          // dynamic keys do not accumulate and stale closures cannot run.
          fetchers.delete(key);
        }
      };
    },
    [key],
  );
  const entry = useSyncExternalStore(subscribe, () => cache.get(key) as Entry<T> | undefined);

  useEffect(() => {
    void load(key);
  }, [key]);

  return {
    data: entry?.data,
    error: entry?.error,
    /** True only when there is no data yet. */
    loading: !entry?.data && (entry?.loading ?? true) && !entry?.error,
    /** True while refreshing data that is already shown. */
    refreshing: Boolean(entry?.data && entry.loading),
    updatedAt: entry?.updatedAt,
    refresh: () => load(key, true),
  };
}
