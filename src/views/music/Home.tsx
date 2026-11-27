import { useMemo } from "react";
import { useSearchParams } from "react-router";
import {
  AlertCircle,
  ChevronLeft,
  ChevronRight,
  Clock3,
  Info,
  Search,
} from "lucide-react";

import { useI18n } from "@/composables";
import {
  useMusicSearch,
  type SearchSource,
} from "@/composables/useMusicSearch";
import { RecommendationsView } from "@/components/music/RecommendationsView";
import { useProviderCapabilities } from "@/components/music/use-provider-capabilities";
import SearchControls from "@/components/music/SearchControls";
import {
  SearchRowsSkeleton,
  VirtualSearchResults,
} from "@/components/music/VirtualSearchResults";
import { flattenSearchResults } from "@/components/music/search-model";
import { MusicEmptyState, MusicPage } from "./MusicPage";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/framework/Tooltip";
import type { AppError, SearchKind } from "@/shared/music";

const searchKinds: SearchKind[] = ["track", "artist", "album", "playlist"];
const searchSources: SearchSource[] = ["all", "netease", "qq"];

function searchKind(value: string | null): SearchKind {
  return searchKinds.find((kind) => kind === value) ?? "track";
}

function searchSource(value: string | null): SearchSource {
  return searchSources.find((source) => source === value) ?? "all";
}

function searchPage(value: string | null) {
  const page = Number(value);
  return Number.isSafeInteger(page) && page > 0 ? page : 1;
}

function errorText(error: AppError, t: ReturnType<typeof useI18n>["t"]) {
  const key =
    error.kind === "timeout"
      ? "Music.search.error.timeout"
      : error.kind === "rate_limited"
        ? "Music.search.error.rateLimited"
        : error.kind === "unauthorized" || error.kind === "session_expired"
          ? "Music.search.error.account"
          : "Music.search.error.unavailable";
  return t(key);
}

export default function MusicHome() {
  const { t } = useI18n();
  const [searchParams, setSearchParams] = useSearchParams();
  const query = searchParams.get("q") ?? "";
  const source = searchSource(searchParams.get("source"));
  const kind = searchKind(searchParams.get("type"));
  const page = searchPage(searchParams.get("page"));
  const { result, error, loading, retry } = useMusicSearch({
    query,
    kind,
    source,
    page,
  });
  const { descriptors, supportsAny } = useProviderCapabilities();
  const recommendationSource = descriptors?.find((descriptor) =>
    descriptor.capabilities.operations.includes("recommendations")
  )?.source;
  const rows = useMemo(
    () =>
      result?.outcomes.flatMap((outcome) =>
        flattenSearchResults(outcome.results, kind)
      ) ?? [],
    [result, kind]
  );
  const failures = result?.outcomes.filter((outcome) => outcome.error) ?? [];
  const capabilityNotices = failures.filter(
    (outcome) => outcome.error?.code === "provider_capability_unsupported"
  );
  const providerFailures = failures.filter(
    (outcome) => outcome.error?.code !== "provider_capability_unsupported"
  );
  const canShowEmpty =
    result?.outcomes.some(
      (outcome) =>
        outcome.results ||
        (outcome.error &&
          outcome.error.code !== "provider_capability_unsupported")
    ) ?? false;
  const hasMore =
    result?.outcomes.some((outcome) => outcome.results?.page.hasMore) ?? false;
  const searching = query.trim().length > 0;

  const updateSearch = (updates: Record<string, string | null>) => {
    const next = new URLSearchParams(searchParams);
    for (const [key, value] of Object.entries(updates)) {
      if (value === null) {
        next.delete(key);
      } else {
        next.set(key, value);
      }
    }
    setSearchParams(next, { replace: true });
  };
  const changeQuery = (nextQuery: string) => {
    updateSearch({ q: nextQuery || null, page: null });
  };
  const changeKind = (nextKind: string) => {
    updateSearch({
      type: nextKind === "track" ? null : nextKind,
      page: null,
    });
  };
  const changeSource = (nextSource: SearchSource) => {
    updateSearch({
      source: nextSource === "all" ? null : nextSource,
      page: null,
    });
  };
  const changePage = (nextPage: number) =>
    updateSearch({ page: nextPage === 1 ? null : String(nextPage) });

  return (
    <MusicPage
      title={t("Music.nav.home")}
      actions={
        <SearchControls
          query={query}
          onQueryChange={changeQuery}
          source={source}
          onSourceChange={changeSource}
          loading={loading}
        />
      }
    >
      {searching ? (
        <section className="flex flex-col gap-4" aria-busy={loading}>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <Tabs value={kind} onValueChange={changeKind}>
              <TabsList aria-label={t("Music.search.type")}>
                {searchKinds.map((searchKind) => (
                  <TabsTrigger key={searchKind} value={searchKind}>
                    {t(`Music.search.kind.${searchKind}`)}
                  </TabsTrigger>
                ))}
              </TabsList>
            </Tabs>
            <div className="flex items-center gap-2">
              <span className="text-muted-foreground text-xs tabular-nums">
                {t("Music.search.page").replace("{page}", String(page))}
              </span>
              <Tooltip content={t("Music.search.previousPage")}>
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  className="size-8"
                  aria-label={t("Music.search.previousPage")}
                  disabled={page <= 1 || loading}
                  onClick={() => changePage(Math.max(1, page - 1))}
                >
                  <ChevronLeft />
                </Button>
              </Tooltip>
              <Tooltip content={t("Music.search.nextPage")}>
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  className="size-8"
                  aria-label={t("Music.search.nextPage")}
                  disabled={!hasMore || loading}
                  onClick={() => changePage(page + 1)}
                >
                  <ChevronRight />
                </Button>
              </Tooltip>
            </div>
          </div>

          {error ? (
            <div className="border-destructive/30 bg-destructive/5 flex items-center gap-3 border-y px-3 py-3 text-sm">
              <AlertCircle className="text-destructive size-4 shrink-0" />
              <span className="min-w-0 flex-1">{errorText(error, t)}</span>
              <Button type="button" variant="outline" size="sm" onClick={retry}>
                {t("Music.search.retry")}
              </Button>
            </div>
          ) : null}

          {capabilityNotices.length > 0 ? (
            <div className="space-y-1 border-y py-2" role="status">
              {capabilityNotices.map((outcome) => (
                <div
                  key={outcome.source}
                  className="text-muted-foreground flex items-center gap-2 px-3 py-1 text-xs"
                >
                  <Info className="size-3.5 shrink-0" />
                  <span>
                    {t("Music.search.capabilityUnsupported")
                      .replace("{source}", t(`Music.source.${outcome.source}`))
                      .replace("{kind}", t(`Music.search.kind.${kind}`))}
                  </span>
                </div>
              ))}
            </div>
          ) : null}

          {providerFailures.length > 0 ? (
            <div className="space-y-1 border-y py-2" role="status">
              {providerFailures.map((outcome) => (
                <div
                  key={outcome.source}
                  className="text-muted-foreground flex items-center gap-2 px-3 py-1 text-xs"
                >
                  <AlertCircle className="text-warning size-3.5 shrink-0" />
                  <span>
                    {t(`Music.source.${outcome.source}`)}:{" "}
                    {errorText(outcome.error!, t)}
                  </span>
                  <code className="text-[10px]">{outcome.error!.code}</code>
                </div>
              ))}
            </div>
          ) : null}

          {loading && rows.length === 0 ? (
            <SearchRowsSkeleton />
          ) : rows.length > 0 ? (
            <VirtualSearchResults rows={rows} />
          ) : !loading && canShowEmpty ? (
            <MusicEmptyState icon={Search} title={t("Music.search.empty")} />
          ) : null}
        </section>
      ) : (
        <>
          {supportsAny("recommendations") && recommendationSource ? (
            <RecommendationsView source={recommendationSource} />
          ) : null}
          <section className="flex flex-col gap-3">
            <h2 className="text-sm font-medium">{t("Music.home.recent")}</h2>
            <MusicEmptyState icon={Clock3} title={t("Music.home.empty")} />
          </section>
        </>
      )}
    </MusicPage>
  );
}
