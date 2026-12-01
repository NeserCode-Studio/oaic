import {
  AlertCircle,
  ChevronLeft,
  ChevronRight,
  LogIn,
  RefreshCw,
} from "lucide-react";

import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { useI18n } from "@/composables";
import { useSettingsDialog } from "@/contexts/settings";
import type { AppError, MusicSource } from "@/shared/music";
import { ProviderLogo } from "./ProviderLogo";

export function LibrarySourceSelector({
  source,
  onChange,
  disabled = false,
}: {
  source: MusicSource;
  onChange: (source: MusicSource) => void;
  disabled?: boolean;
}) {
  const { t } = useI18n();
  return (
    <ToggleGroup
      type="single"
      value={source}
      onValueChange={(value) => {
        if (value === "netease" || value === "qq") onChange(value);
      }}
      aria-label={t("Music.search.source")}
      variant="outline"
      className="shrink-0"
    >
      {(["netease", "qq"] as const).map((item) => {
        const label = t(`Music.source.${item}`);
        return (
          <ToggleGroupItem
            key={item}
            value={item}
            aria-label={label}
            title={label}
            disabled={disabled}
            className="size-9 p-2"
          >
            <ProviderLogo source={item} />
          </ToggleGroupItem>
        );
      })}
    </ToggleGroup>
  );
}

export function LibraryError({
  error,
  source,
  onRetry,
}: {
  error: AppError;
  source: MusicSource;
  onRetry: () => void;
}) {
  const { t } = useI18n();
  const { openSettings } = useSettingsDialog();
  const unsupported = error.code === "provider_capability_unsupported";
  const loginRequired =
    error.kind === "unauthorized" || error.kind === "session_expired";
  const title = unsupported
    ? t("Music.library.unsupported").replace(
        "{source}",
        t(`Music.source.${source}`)
      )
    : loginRequired
      ? t("Music.library.loginRequired")
      : t("Music.library.failed");

  return (
    <div className="bg-muted/20 flex min-h-48 flex-col items-center justify-center gap-4 rounded-lg px-6 py-10 text-center">
      <AlertCircle className="text-muted-foreground size-7" />
      <p className="text-muted-foreground max-w-md text-sm break-words">
        {title}
      </p>
      {loginRequired ? (
        <Button
          variant="outline"
          size="sm"
          onClick={() => openSettings("accounts")}
        >
          <LogIn />
          {t("Music.library.signIn")}
        </Button>
      ) : null}
      {!unsupported && !loginRequired ? (
        <Button variant="outline" size="sm" onClick={onRetry}>
          <RefreshCw />
          {t("Music.search.retry")}
        </Button>
      ) : null}
    </div>
  );
}

export function LibrarySnapshotNotice({
  stale,
  syncedAtMs,
}: {
  stale: boolean;
  syncedAtMs: number;
}) {
  const { t } = useI18n();
  if (!stale) return null;
  const time = new Date(syncedAtMs).toLocaleString();
  return (
    <div className="bg-muted/40 text-muted-foreground flex items-start gap-2 rounded-lg px-3 py-2 text-xs">
      <AlertCircle className="mt-0.5 size-3.5 shrink-0" />
      <span>{t("Music.library.stale").replace("{time}", time)}</span>
    </div>
  );
}

export function LibraryPagination({
  page,
  hasMore,
  disabled = false,
  onChange,
}: {
  page: number;
  hasMore: boolean;
  disabled?: boolean;
  onChange: (page: number) => void;
}) {
  const { t } = useI18n();
  return (
    <div className="flex items-center justify-end gap-2">
      <Button
        variant="outline"
        size="icon"
        className="size-8"
        aria-label={t("Music.search.previousPage")}
        title={t("Music.search.previousPage")}
        disabled={disabled || page <= 1}
        onClick={() => onChange(page - 1)}
      >
        <ChevronLeft />
      </Button>
      <span className="text-muted-foreground min-w-16 text-center text-xs tabular-nums">
        {t("Music.search.page").replace("{page}", String(page))}
      </span>
      <Button
        variant="outline"
        size="icon"
        className="size-8"
        aria-label={t("Music.search.nextPage")}
        title={t("Music.search.nextPage")}
        disabled={disabled || !hasMore}
        onClick={() => onChange(page + 1)}
      >
        <ChevronRight />
      </Button>
    </div>
  );
}
