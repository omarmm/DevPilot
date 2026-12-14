import { StrictMode, type ReactNode } from "react";
import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invalidate, resetQueryCache, useQuery } from "../lib/query";

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (err: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (err: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/** Fetcher whose every call returns a fresh deferred, recorded in order. */
function queuedFetcher() {
  const pending: Deferred<string>[] = [];
  const fetcher = vi.fn(() => {
    const d = deferred<string>();
    pending.push(d);
    return d.promise;
  });
  return { fetcher, pending };
}

beforeEach(() => {
  resetQueryCache();
});

describe("query cache", () => {
  it("shows initial loading and then the successful fetch", async () => {
    const { fetcher, pending } = queuedFetcher();
    const { result } = renderHook(() => useQuery("initial", fetcher));

    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(result.current.loading).toBe(true);
    expect(result.current.data).toBeUndefined();
    expect(result.current.error).toBeUndefined();

    await act(async () => {
      pending[0]!.resolve("first");
    });

    expect(result.current.data).toBe("first");
    expect(result.current.loading).toBe(false);
    expect(result.current.refreshing).toBe(false);
    expect(result.current.error).toBeUndefined();
    expect(typeof result.current.updatedAt).toBe("number");
  });

  it("refreshes while cached data exists (stale-while-revalidate)", async () => {
    const { fetcher, pending } = queuedFetcher();
    const { result } = renderHook(() => useQuery("refresh", fetcher));
    await act(async () => {
      pending[0]!.resolve("first");
    });
    expect(result.current.data).toBe("first");

    let refreshPromise!: Promise<void>;
    act(() => {
      refreshPromise = result.current.refresh();
    });
    expect(fetcher).toHaveBeenCalledTimes(2);
    expect(result.current.data).toBe("first");
    expect(result.current.refreshing).toBe(true);
    expect(result.current.loading).toBe(false);

    await act(async () => {
      pending[1]!.resolve("second");
    });
    await refreshPromise;
    expect(result.current.data).toBe("second");
    expect(result.current.refreshing).toBe(false);
    expect(result.current.loading).toBe(false);
  });

  it("preserves previously cached data when a refresh fails", async () => {
    const { fetcher, pending } = queuedFetcher();
    const { result } = renderHook(() => useQuery("error-preserves", fetcher));
    await act(async () => {
      pending[0]!.resolve("first");
    });

    act(() => {
      void result.current.refresh();
    });
    await act(async () => {
      pending[1]!.reject(new Error("boom"));
    });

    expect(result.current.data).toBe("first");
    expect(result.current.error?.message).toBe("boom");
    expect(result.current.loading).toBe(false);
    expect(result.current.refreshing).toBe(false);
  });

  it("invalidate during an in-flight request starts a genuinely fresh request", async () => {
    const { fetcher, pending } = queuedFetcher();
    const { result } = renderHook(() => useQuery("invalidate-inflight", fetcher));
    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(result.current.loading).toBe(true);

    act(() => {
      invalidate("invalidate-inflight");
    });
    expect(fetcher).toHaveBeenCalledTimes(2);

    await act(async () => {
      pending[1]!.resolve("new");
    });
    expect(result.current.data).toBe("new");
    expect(result.current.loading).toBe(false);
  });

  it("an older request completing after a newer one does not overwrite it", async () => {
    const { fetcher, pending } = queuedFetcher();
    const { result } = renderHook(() => useQuery("older-after-newer", fetcher));

    act(() => {
      invalidate("older-after-newer");
    });
    expect(fetcher).toHaveBeenCalledTimes(2);

    await act(async () => {
      pending[1]!.resolve("new");
    });
    expect(result.current.data).toBe("new");

    // The superseded first request settles last: its result must be ignored.
    await act(async () => {
      pending[0]!.resolve("old");
    });
    expect(result.current.data).toBe("new");
    expect(result.current.error).toBeUndefined();

    // Same guarantee for a superseded request that fails after a newer success.
    act(() => {
      invalidate("older-after-newer");
    });
    act(() => {
      invalidate("older-after-newer");
    });
    expect(fetcher).toHaveBeenCalledTimes(4);
    await act(async () => {
      pending[3]!.resolve("newest");
    });
    await act(async () => {
      pending[2]!.reject(new Error("stale failure"));
    });
    expect(result.current.data).toBe("newest");
    expect(result.current.error).toBeUndefined();
  });

  it("cleans up fetchers for obsolete dynamic keys without breaking resubscription", async () => {
    const a = queuedFetcher();
    const b = queuedFetcher();
    const { result, rerender, unmount } = renderHook(
      (props: { k: string; f: () => Promise<string> }) => useQuery(props.k, props.f),
      { initialProps: { k: "projects:details:/a", f: a.fetcher } },
    );
    await act(async () => {
      a.pending[0]!.resolve("A");
    });
    expect(result.current.data).toBe("A");

    rerender({ k: "projects:details:/b", f: b.fetcher });
    expect(b.fetcher).toHaveBeenCalledTimes(1);
    await act(async () => {
      b.pending[0]!.resolve("B");
    });
    expect(result.current.data).toBe("B");

    // Key /a has no subscriber any more: invalidating it must not refetch,
    // while the live /b key still refetches under the shared prefix.
    act(() => {
      invalidate("projects:details:/a");
    });
    expect(a.fetcher).toHaveBeenCalledTimes(1);
    expect(b.fetcher).toHaveBeenCalledTimes(1);

    act(() => {
      invalidate("projects");
    });
    expect(a.fetcher).toHaveBeenCalledTimes(1);
    expect(b.fetcher).toHaveBeenCalledTimes(2);
    await act(async () => {
      b.pending[1]!.resolve("B2");
    });
    expect(result.current.data).toBe("B2");

    // Returning to /a re-registers its fetcher, shows cached data while
    // revalidating, and can fetch again.
    rerender({ k: "projects:details:/a", f: a.fetcher });
    expect(a.fetcher).toHaveBeenCalledTimes(2);
    expect(result.current.data).toBe("A");
    expect(result.current.refreshing).toBe(true);
    await act(async () => {
      a.pending[1]!.resolve("A2");
    });
    expect(result.current.data).toBe("A2");

    unmount();
    act(() => {
      invalidate("projects");
    });
    expect(a.fetcher).toHaveBeenCalledTimes(2);
    expect(b.fetcher).toHaveBeenCalledTimes(2);
  });

  it("reset notifies subscribers and pre-reset in-flight results cannot repopulate the cache", async () => {
    const { fetcher, pending } = queuedFetcher();
    const { result } = renderHook(() => useQuery("resettable", fetcher));
    await act(async () => {
      pending[0]!.resolve("first");
    });
    expect(result.current.data).toBe("first");

    act(() => {
      void result.current.refresh();
    });
    expect(fetcher).toHaveBeenCalledTimes(2);
    expect(result.current.data).toBe("first");

    act(() => {
      resetQueryCache();
    });
    // Subscribers were notified: the cleared cache is visible immediately,
    // and reset does not itself start a new fetch.
    expect(result.current.data).toBeUndefined();
    expect(result.current.loading).toBe(true);
    expect(fetcher).toHaveBeenCalledTimes(2);

    await act(async () => {
      pending[1]!.resolve("stale");
    });
    expect(result.current.data).toBeUndefined();

    // The mounted hook can still fetch fresh data after a reset.
    act(() => {
      void result.current.refresh();
    });
    expect(fetcher).toHaveBeenCalledTimes(3);
    await act(async () => {
      pending[2]!.resolve("fresh");
    });
    expect(result.current.data).toBe("fresh");
    expect(result.current.loading).toBe(false);
  });

  it("multiple subscribers share one in-flight request and one fetcher registration", async () => {
    const { fetcher, pending } = queuedFetcher();
    const first = renderHook(() => useQuery("shared", fetcher));
    const second = renderHook(() => useQuery("shared", fetcher));

    expect(fetcher).toHaveBeenCalledTimes(1);
    await act(async () => {
      pending[0]!.resolve("shared-1");
    });
    expect(first.result.current.data).toBe("shared-1");
    expect(second.result.current.data).toBe("shared-1");

    act(() => {
      invalidate("shared");
    });
    expect(fetcher).toHaveBeenCalledTimes(2);
    await act(async () => {
      pending[1]!.resolve("shared-2");
    });
    expect(first.result.current.data).toBe("shared-2");
    expect(second.result.current.data).toBe("shared-2");

    // Unmounting one subscriber must not unregister the fetcher while the
    // other subscriber remains.
    first.unmount();
    act(() => {
      invalidate("shared");
    });
    expect(fetcher).toHaveBeenCalledTimes(3);
    await act(async () => {
      pending[2]!.resolve("shared-3");
    });
    expect(second.result.current.data).toBe("shared-3");

    // After the last subscriber leaves, the fetcher is cleaned up.
    second.unmount();
    act(() => {
      invalidate("shared");
    });
    expect(fetcher).toHaveBeenCalledTimes(3);
  });

  it("subscribers with equivalent (distinct) fetchers share the key's data source", async () => {
    // Contract: one key = one stable source; sharing components pass
    // equivalent fetchers, here distinct wrappers over the same source
    // (as two components each passing `() => api.something()` would).
    const source = queuedFetcher();
    const fetcherA = () => source.fetcher();
    const fetcherB = () => source.fetcher();
    const first = renderHook(() => useQuery("shared-equivalent", fetcherA));
    const second = renderHook(() => useQuery("shared-equivalent", fetcherB));

    expect(source.fetcher).toHaveBeenCalledTimes(1);
    await act(async () => {
      source.pending[0]!.resolve("same");
    });
    expect(first.result.current.data).toBe("same");
    expect(second.result.current.data).toBe("same");

    act(() => {
      invalidate("shared-equivalent");
    });
    expect(source.fetcher).toHaveBeenCalledTimes(2);
    await act(async () => {
      source.pending[1]!.resolve("same-2");
    });
    expect(first.result.current.data).toBe("same-2");
    expect(second.result.current.data).toBe("same-2");
  });

  it("still loads under StrictMode simulated remounts", async () => {
    const { fetcher, pending } = queuedFetcher();
    const { result } = renderHook(() => useQuery("strict", fetcher), {
      wrapper: ({ children }: { children: ReactNode }) => <StrictMode>{children}</StrictMode>,
    });

    expect(fetcher.mock.calls.length).toBeGreaterThan(0);
    await act(async () => {
      pending[0]!.resolve("strict-data");
    });
    expect(result.current.data).toBe("strict-data");
    expect(result.current.loading).toBe(false);
  });
});
