import { useCallback, useEffect, useRef, useState } from "react";

import { getTrackAccess } from "@/lib/music-api";
import { MUSIC_UI_EVENTS, type Track, type TrackAccess } from "@/shared/music";

export function useTrackAccess(track: Track) {
  const request = useRef(0);
  const [access, setAccess] = useState<TrackAccess | null>(null);
  const [revision, setRevision] = useState(0);
  const source = track.id.source;
  const nativeId = track.id.nativeId;

  useEffect(() => {
    const current = ++request.current;
    setAccess(null);
    void getTrackAccess(track)
      .then((result) => {
        if (current === request.current) setAccess(result);
      })
      .catch(() => {
        // Access hints must not block playback when local session inspection fails.
      });
    return () => {
      request.current += 1;
    };
  }, [nativeId, revision, source, track]);

  const reload = useCallback(() => setRevision((value) => value + 1), []);
  useEffect(() => {
    window.addEventListener(MUSIC_UI_EVENTS.accountChanged, reload);
    return () =>
      window.removeEventListener(MUSIC_UI_EVENTS.accountChanged, reload);
  }, [reload]);

  return access;
}
