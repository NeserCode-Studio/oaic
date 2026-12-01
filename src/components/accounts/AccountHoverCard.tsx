import { useCallback, useEffect, useRef, useState } from "react";
import { AlertCircle, LogIn, RefreshCw, Settings2 } from "lucide-react";

import { ProviderLogo } from "@/components/music/ProviderLogo";
import { CoverImage } from "@/components/music/CoverImage";
import { Tooltip } from "@/components/framework/Tooltip";
import { Avatar, AvatarFallback } from "@/components/ui/avatar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  HoverCard,
  HoverCardContent,
  HoverCardTrigger,
} from "@/components/ui/hover-card";
import { useI18n } from "@/composables";
import { useSettingsDialog } from "@/contexts/settings";
import { asAppError, getUserProfile } from "@/lib/music-api";
import {
  MUSIC_UI_EVENTS,
  type AppError,
  type LibrarySnapshot,
  type UserProfile,
} from "@/shared/music";
import { cn } from "@/lib/utils";

function ProfileAvatar({
  profile,
  className = "size-6",
}: {
  profile: UserProfile | null;
  className?: string;
}) {
  if (profile?.avatarUrl) {
    return (
      <CoverImage
        source="netease"
        url={profile.avatarUrl}
        kind="artist"
        className={cn("rounded-full", className)}
      />
    );
  }
  return (
    <Avatar className={className}>
      <AvatarFallback>
        <ProviderLogo source="netease" className="size-1/2" />
      </AvatarFallback>
    </Avatar>
  );
}

function formatOptionalNumber(value: number | null) {
  return value?.toLocaleString() ?? "-";
}

export default function AccountHoverCard() {
  const { t } = useI18n();
  const { openSettings } = useSettingsDialog();
  const requestRef = useRef(0);
  const [snapshot, setSnapshot] = useState<LibrarySnapshot<UserProfile> | null>(
    null
  );
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const profile = snapshot?.data ?? null;
  const loginRequired =
    error?.kind === "unauthorized" || error?.kind === "session_expired";
  const vipStatus = profile
    ? profile.vipType === null
      ? t("Music.account.vip.unknown")
      : profile.vipType > 0
        ? t("Music.account.vip.active")
        : t("Music.account.vip.inactive")
    : null;
  const showStatus = !profile || error !== null || snapshot?.stale === true;

  const loadProfile = useCallback(async () => {
    const request = ++requestRef.current;
    setLoading(true);
    setError(null);
    try {
      const next = await getUserProfile("netease");
      if (request === requestRef.current) setSnapshot(next);
    } catch (reason) {
      if (request !== requestRef.current) return;
      const nextError = asAppError(reason);
      setError(nextError);
      if (
        nextError.kind === "unauthorized" ||
        nextError.kind === "session_expired"
      ) {
        setSnapshot(null);
      }
    } finally {
      if (request === requestRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadProfile();
    const handleAccountChanged = () => {
      setSnapshot(null);
      void loadProfile();
    };
    window.addEventListener(
      MUSIC_UI_EVENTS.accountChanged,
      handleAccountChanged
    );
    return () => {
      requestRef.current += 1;
      window.removeEventListener(
        MUSIC_UI_EVENTS.accountChanged,
        handleAccountChanged
      );
    };
  }, [loadProfile]);

  return (
    <HoverCard openDelay={200} closeDelay={150}>
      <Tooltip content={profile?.nickname ?? t("Music.account.trigger")}>
        <HoverCardTrigger asChild>
          <Button
            type="button"
            variant="ghost"
            className="focus-visible:ring-ring h-full w-9 rounded-none p-0 focus-visible:ring-2 focus-visible:outline-none focus-visible:ring-inset"
            aria-label={t("Music.account.trigger")}
          >
            <span className="flex items-center [&>[data-slot=avatar]+[data-slot=avatar]]:-ml-[3px]">
              <ProfileAvatar
                profile={profile}
                className="ring-background size-5 ring-2"
              />
            </span>
          </Button>
        </HoverCardTrigger>
      </Tooltip>
      <HoverCardContent align="end" sideOffset={6} className="w-80 p-0">
        <div className="flex items-start gap-3 border-b px-4 py-3">
          <ProfileAvatar profile={profile} className="size-11 border" />
          <div className="min-w-0 flex-1">
            <div className="flex min-w-0 items-center gap-2">
              <p className="min-w-0 truncate text-sm font-semibold">
                {profile?.nickname ?? t("Music.source.netease")}
              </p>
              {profile?.level != null ? (
                <Badge
                  variant="secondary"
                  className="shrink-0 px-1.5 text-[10px]"
                >
                  {t("Music.account.level").replace(
                    "{level}",
                    String(profile.level)
                  )}
                </Badge>
              ) : null}
            </div>
            {profile ? (
              <div className="text-muted-foreground mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px]">
                <span className="whitespace-nowrap">{vipStatus}</span>
                <span className="whitespace-nowrap tabular-nums">
                  {t("Music.account.vip.level").replace(
                    "{level}",
                    formatOptionalNumber(profile.vipLevel)
                  )}
                </span>
                <span className="whitespace-nowrap tabular-nums">
                  {t("Music.account.vip.experience").replace(
                    "{value}",
                    formatOptionalNumber(profile.vipExperience)
                  )}
                </span>
              </div>
            ) : (
              <p className="text-muted-foreground mt-1 truncate text-xs">
                {loading
                  ? t("Music.account.loading")
                  : loginRequired
                    ? t("Music.account.notLoggedIn")
                    : t("Music.account.trigger")}
              </p>
            )}
          </div>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="size-8 shrink-0"
            aria-label={t("Music.account.refresh")}
            title={t("Music.account.refresh")}
            disabled={loading}
            onClick={() => void loadProfile()}
          >
            <RefreshCw className={loading ? "animate-spin" : undefined} />
          </Button>
        </div>

        {showStatus ? (
          <div
            className={profile ? "px-4 py-2" : "px-4 py-3"}
            aria-busy={loading}
          >
            {!profile ? (
              loading ? (
                <div className="flex min-h-12 items-center justify-center gap-2">
                  <RefreshCw className="text-muted-foreground size-4 animate-spin" />
                  <span className="text-muted-foreground text-xs">
                    {t("Music.account.loading")}
                  </span>
                </div>
              ) : (
                <div className="flex min-h-12 items-center gap-2">
                  <AlertCircle className="text-muted-foreground size-4 shrink-0" />
                  <p className="text-muted-foreground text-xs break-words">
                    {loginRequired
                      ? error?.kind === "session_expired"
                        ? t("Music.account.sessionExpired")
                        : t("Music.account.notLoggedIn")
                      : t("Music.account.failed")}
                  </p>
                </div>
              )
            ) : null}
            {profile && error ? (
              <p className="text-destructive text-xs">
                {t("Music.account.failed")}
              </p>
            ) : null}
            {snapshot?.stale ? (
              <p className="text-muted-foreground mt-1 text-xs">
                {t("Music.library.stale").replace(
                  "{time}",
                  new Date(snapshot.syncedAtMs).toLocaleString()
                )}
              </p>
            ) : null}
          </div>
        ) : null}

        <div className={showStatus ? "border-t p-3" : "p-3"}>
          <Button
            type="button"
            variant="outline"
            className="w-full"
            onClick={() => openSettings("accounts")}
          >
            {profile ? <Settings2 /> : <LogIn />}
            {t(profile ? "Music.account.settings" : "Music.account.signIn")}
          </Button>
        </div>
      </HoverCardContent>
    </HoverCard>
  );
}
