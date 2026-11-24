import { useCallback, useEffect, useRef, useState } from "react";

import { asAppError, cancelMusicSearch, searchMusic } from "@/lib/music-api";
import type {
  AggregateSearchResult,
  AppError,
  MusicSource,
  SearchKind,
} from "@/shared/music";

export type SearchSource = MusicSource | "all";

interface SearchOptions {
  query: string;
  kind: SearchKind;
  source: SearchSource;
  page: number;
}

const PAGE_SIZE = 20;
const SEARCH_DEBOUNCE_MS = 350;
const RESULT_CACHE_LIMIT = 8;
const resultCache = new Map<string, AggregateSearchResult>();
let requestSequence = 0;

function resultCacheKey(
  query: string,
  kind: SearchKind,
  source: SearchSource,
  page: number
) {
  return JSON.stringify([query.trim(), kind, source, page]);
}

function rememberResult(key: string, result: AggregateSearchResult) {
  resultCache.delete(key);
  resultCache.set(key, result);
  if (resultCache.size > RESULT_CACHE_LIMIT) {
    const oldest = resultCache.keys().next().value;
    if (oldest) resultCache.delete(oldest);
  }
}

export function useMusicSearch({ query, kind, source, page }: SearchOptions) {
  const cacheKey = resultCacheKey(query, kind, source, page);
  const [result, setResult] = useState<AggregateSearchResult | null>(
    () => resultCache.get(cacheKey) ?? null
  );
  const [error, setError] = useState<AppError | null>(null);
  const [loading, setLoading] = useState(false);
  const [retryRevision, setRetryRevision] = useState(0);
  const generation = useRef(0);
  const activeRequest = useRef<string | null>(null);

  const cancelActive = useCallback(() => {
    const requestId = activeRequest.current;
    activeRequest.current = null;
    if (requestId) {
      void cancelMusicSearch(requestId).catch(() => undefined);
    }
  }, []);

  useEffect(() => {
    const normalizedQuery = query.trim();
    generation.current += 1;
    const currentGeneration = generation.current;
    cancelActive();

    if (!normalizedQuery) {
      setResult(null);
      setError(null);
      setLoading(false);
      return;
    }

    setResult(resultCache.get(cacheKey) ?? null);
    setError(null);
    setLoading(true);
    const timer = globalThis.setTimeout(() => {
      const requestId = `search-${Date.now()}-${++requestSequence}`;
      activeRequest.current = requestId;
      void searchMusic(
        {
          query: normalizedQuery,
          kind,
          page: { page, limit: PAGE_SIZE },
        },
        requestId,
        source === "all" ? null : [source]
      )
        .then((nextResult) => {
          if (generation.current !== currentGeneration) return;
          rememberResult(cacheKey, nextResult);
          setResult(nextResult);
          setError(null);
        })
        .catch((reason: unknown) => {
          if (generation.current !== currentGeneration) return;
          setError(asAppError(reason));
        })
        .finally(() => {
          if (generation.current !== currentGeneration) return;
          activeRequest.current = null;
          setLoading(false);
        });
    }, SEARCH_DEBOUNCE_MS);

    return () => globalThis.clearTimeout(timer);
  }, [query, kind, source, page, cacheKey, retryRevision, cancelActive]);

  useEffect(
    () => () => {
      generation.current += 1;
      cancelActive();
    },
    [cancelActive]
  );

  const retry = useCallback(() => setRetryRevision((value) => value + 1), []);

  return { result, error, loading, retry };
}
