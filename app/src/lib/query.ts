import { useCallback, useEffect, useRef, useSyncExternalStore } from "react";
import { AppError } from "./ipc";

/**
 * Tiny stale-while-revalidate cache: returning to a screen shows the last
 * snapshot instantly while a fresh one loads. Keys are invalidated after
 * tasks that change system state.
 */
interface Entry<T> {
  data?: T;
  error?: AppError;
  loading: boolean;
  updatedAt?: number;
  promise?: Promise<void>;
}

const cache = new Map<string, Entry<unknown>>();
const subscribers = new Map<string, Set<() => void>>();
const fetchers = new Map<string, () => Promise<unknown>>();

function notify(key: string) {
  subscribers.get(key)?.forEach((fn) => fn());
}

function load(key: string): Promise<void> {
  const fetcher = fetchers.get(key);
  const entry = (cache.get(key) ?? { loading: false }) as Entry<unknown>;
  if (!fetcher) return Promise.resolve();
  if (entry.promise) return entry.promise;
  const promise = fetcher()
    .then((data) => {
      cache.set(key, { data, loading: false, updatedAt: Date.now() });
    })
    .catch((err) => {
      cache.set(key, { ...entry, error: AppError.from(err), loading: false, promise: undefined });
    })
    .finally(() => notify(key));
  cache.set(key, { ...entry, loading: true, error: undefined, promise });
  notify(key);
  return promise;
}

/** Refetch every cached query whose key starts with one of `prefixes`. */
export function invalidate(...prefixes: string[]) {
  for (const key of fetchers.keys()) {
    if (prefixes.some((p) => key === p || key.startsWith(`${p}:`))) void load(key);
  }
}

export function resetQueryCache() {
  cache.clear();
  fetchers.clear();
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
      if (!subscribers.has(key)) subscribers.set(key, new Set());
      subscribers.get(key)!.add(cb);
      return () => subscribers.get(key)?.delete(cb);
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
    loading: !entry?.data && (entry?.loading ?? true) && !entry?.error,
    refreshing: Boolean(entry?.data && entry.loading),
    updatedAt: entry?.updatedAt,
    refresh: () => load(key),
  };
}
