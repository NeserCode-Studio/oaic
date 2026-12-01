import { useEffect, useRef, type MouseEventHandler } from "react";
import { useNavigate } from "react-router";

import { detailPath } from "@/components/music/search-model";
import { playNow } from "@/lib/music-api";
import { runPlaybackCommand } from "@/lib/playback-store";
import type { Track } from "@/shared/music";

const SINGLE_CLICK_DELAY_MS = 300;

interface TrackActivationOptions {
  selectionMode?: boolean;
  onToggleSelection?: (track: Track) => void;
  onBeforeNavigate?: () => void;
}

export function useTrackActivation(
  track: Track | null,
  options: TrackActivationOptions = {}
): {
  onClick: MouseEventHandler<HTMLElement>;
  onDoubleClick: MouseEventHandler<HTMLElement>;
} {
  const navigate = useNavigate();
  const timer = useRef<number | null>(null);

  const cancelPendingClick = () => {
    if (timer.current === null) return;
    window.clearTimeout(timer.current);
    timer.current = null;
  };

  useEffect(() => cancelPendingClick, []);

  const onClick: MouseEventHandler<HTMLElement> = (event) => {
    if (!track || event.defaultPrevented || event.button !== 0) return;
    cancelPendingClick();
    timer.current = window.setTimeout(() => {
      timer.current = null;
      if (options.selectionMode) {
        options.onToggleSelection?.(track);
      } else {
        options.onBeforeNavigate?.();
        navigate(detailPath("track", track.id));
      }
    }, SINGLE_CLICK_DELAY_MS);
  };

  const onDoubleClick: MouseEventHandler<HTMLElement> = (event) => {
    if (!track) return;
    event.preventDefault();
    event.stopPropagation();
    cancelPendingClick();
    void runPlaybackCommand(() => playNow(track));
  };

  return { onClick, onDoubleClick };
}
