import { useState } from "react";
import {
  AlertCircle,
  Link2,
  LoaderCircle,
  LogIn,
  RefreshCw,
} from "lucide-react";

import { Button } from "@/components/ui/button";
import { useI18n } from "@/composables";
import { useSettingsDialog } from "@/contexts/settings";
import { type AppError, type Track, type TrackAccess } from "@/shared/music";
import { playbackErrorMessageKey } from "./playback-error";

export function TrackAccessNotice({
  access,
  onFindSources,
}: {
  access: TrackAccess;
  onFindSources: () => void;
}) {
  const { t } = useI18n();
  const { openSettings } = useSettingsDialog();
  if (access.restriction === "none") return null;
  const loginRequired = ["login_required", "session_expired"].includes(
    access.restriction
  );
  const destructive = access.restriction !== "vip_required";

  return (
    <div
      className={`flex flex-wrap items-center gap-3 border-y px-3 py-3 text-sm ${
        destructive ? "border-destructive/30 bg-destructive/5" : "bg-muted/30"
      }`}
      role="status"
    >
      <AlertCircle
        className={`size-4 shrink-0 ${destructive ? "text-destructive" : "text-muted-foreground"}`}
      />
      <div className="min-w-0 flex-1 basis-56">
        <p>{t(`Music.access.${access.restriction}`)}</p>
        {loginRequired && access.source === "qq" ? (
          <p className="text-muted-foreground mt-1 text-xs">
            {t("Music.access.qqLoginUnavailable")}
          </p>
        ) : null}
      </div>
      {loginRequired && access.source === "netease" ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => openSettings("general")}
        >
          <LogIn />
          {t("Music.account.signIn")}
        </Button>
      ) : null}
      <Button type="button" variant="outline" size="sm" onClick={onFindSources}>
        <Link2 />
        {t("Music.matches.find")}
      </Button>
    </div>
  );
}

export function PlaybackErrorNotice({
  track,
  error,
  onRetry,
  onFindSources,
}: {
  track: Track;
  error: AppError;
  onRetry: () => void;
  onFindSources: () => void;
}) {
  const { t } = useI18n();
  const { openSettings } = useSettingsDialog();
  const [retrying, setRetrying] = useState(false);
  const loginRequired =
    error.kind === "unauthorized" || error.kind === "session_expired";

  async function retry() {
    if (retrying) return;
    setRetrying(true);
    try {
      await onRetry();
    } finally {
      setRetrying(false);
    }
  }

  return (
    <div
      className="border-destructive/30 bg-destructive/5 flex flex-wrap items-center gap-3 border-y px-3 py-3 text-sm"
      role="alert"
    >
      <AlertCircle className="text-destructive size-4 shrink-0" />
      <div className="min-w-0 flex-1 basis-56">
        <p>{t(playbackErrorMessageKey(error))}</p>
        <code className="text-muted-foreground text-[10px]">{error.code}</code>
      </div>
      {loginRequired && track.id.source === "netease" ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => openSettings("general")}
        >
          <LogIn />
          {t("Music.account.signIn")}
        </Button>
      ) : null}
      <Button
        type="button"
        variant="outline"
        size="sm"
        disabled={retrying}
        onClick={() => void retry()}
      >
        {retrying ? <LoaderCircle className="animate-spin" /> : <RefreshCw />}
        {t("Music.search.retry")}
      </Button>
      <Button type="button" variant="outline" size="sm" onClick={onFindSources}>
        <Link2 />
        {t("Music.matches.find")}
      </Button>
    </div>
  );
}
