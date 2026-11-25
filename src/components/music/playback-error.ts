import type { AppError } from "@/shared/music";

const ERROR_KEYS: Record<string, string> = {
  netease_vip_required: "Music.player.error.netease_vip_required",
  netease_media_unavailable: "Music.player.error.netease_media_unavailable",
  netease_session_required: "Music.player.error.netease_session_required",
  qq_media_access_denied: "Music.player.error.qq_media_access_denied",
  qq_session_expired: "Music.player.error.qq_session_expired",
  media_quality_unavailable: "Music.player.error.media_quality_unavailable",
  qq_media_domain_missing: "Music.player.error.qq_media_domain_missing",
};

export function playbackErrorMessageKey(error: AppError) {
  if (error.kind === "session_expired") {
    return "Music.player.error.sessionExpired";
  }
  if (error.kind === "unauthorized") {
    return "Music.player.error.loginRequired";
  }
  return ERROR_KEYS[error.code] ?? "Music.player.error.generic";
}
