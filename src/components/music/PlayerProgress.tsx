import { useEffect, useRef, useState } from "react";

import { useI18n } from "@/composables";
import { formatDuration } from "@/components/music/search-model";
import { Slider } from "@/components/ui/slider";
import { seekPlayback } from "@/lib/music-api";
import { runPlaybackCommand, usePlaybackProgress } from "@/lib/playback-store";
import type { AppError, PlaybackSnapshot, Track } from "@/shared/music";

const PLAYER_SEEK_STEP_MS = 5_000;
const PLAYER_POSITION_FORWARD_SNAP_THRESHOLD_MS = 5_000;
const PLAYER_POSITION_BACKWARD_SNAP_MS = 500;
const PLAYER_POSITION_MAX_CORRECTION_RATE = 0.75;

function useLinearPlaybackPosition(
  positionMs: number,
  durationMs: number,
  playing: boolean,
  stateVersion: number
) {
  const [displayPositionMs, setDisplayPositionMs] = useState(positionMs);
  const displayPosition = useRef(positionMs);
  const anchor = useRef({
    positionMs,
    startedAt: performance.now(),
  });
  const previousSourcePosition = useRef(positionMs);
  const previousPlaying = useRef(playing);
  const previousStateVersion = useRef(stateVersion);

  useEffect(() => {
    const now = performance.now();
    const sourceDeltaMs = positionMs - previousSourcePosition.current;
    const shouldSnap =
      !playing ||
      !previousPlaying.current ||
      stateVersion !== previousStateVersion.current ||
      sourceDeltaMs < -PLAYER_POSITION_BACKWARD_SNAP_MS ||
      sourceDeltaMs > PLAYER_POSITION_FORWARD_SNAP_THRESHOLD_MS;
    anchor.current = {
      positionMs,
      startedAt: now,
    };
    previousSourcePosition.current = positionMs;
    previousPlaying.current = playing;
    previousStateVersion.current = stateVersion;
    if (shouldSnap) {
      displayPosition.current = positionMs;
      setDisplayPositionMs(positionMs);
    }
  }, [playing, positionMs, stateVersion]);

  useEffect(() => {
    if (!playing) return;
    let frame = 0;
    let previousFrameAt = performance.now();
    const update = (now: number) => {
      const current = anchor.current;
      const elapsedMs = Math.max(0, now - current.startedAt);
      const frameElapsedMs = Math.min(50, Math.max(0, now - previousFrameAt));
      previousFrameAt = now;
      const upperBoundMs =
        durationMs > 0 ? durationMs : Number.POSITIVE_INFINITY;
      const idealPositionMs = current.positionMs + elapsedMs;
      const correctionMs = Math.max(
        -frameElapsedMs * PLAYER_POSITION_MAX_CORRECTION_RATE,
        Math.min(
          frameElapsedMs * PLAYER_POSITION_MAX_CORRECTION_RATE,
          idealPositionMs - displayPosition.current
        )
      );
      const nextPositionMs = Math.min(
        upperBoundMs,
        displayPosition.current + frameElapsedMs + correctionMs
      );
      displayPosition.current = nextPositionMs;
      setDisplayPositionMs(nextPositionMs);
      frame = requestAnimationFrame(update);
    };
    frame = requestAnimationFrame(update);
    return () => cancelAnimationFrame(frame);
  }, [durationMs, playing]);

  return playing ? displayPositionMs : positionMs;
}

export function PlayerProgress({
  hasTrack,
  playback,
  playbackFailure,
  track,
}: {
  hasTrack: boolean;
  playback: PlaybackSnapshot;
  playbackFailure: AppError | null;
  track: Track | null;
}) {
  const { t } = useI18n();
  const progress = usePlaybackProgress();
  const [seekValue, setSeekValue] = useState<number | null>(null);
  const [seekCommitted, setSeekCommitted] = useState(false);
  const seekStartStateVersion = useRef<number | null>(null);
  // Radix emits a matching onValueChange after onValueCommit for keyboard steps.
  const lastCommittedValue = useRef<number | null>(null);
  const durationMs = progress.durationMs || track?.durationMs || 0;
  const livePositionMs =
    durationMs > 0
      ? Math.min(progress.positionMs, durationMs)
      : progress.positionMs;
  const playing = playback.state === "playing";
  const smoothPositionMs = useLinearPlaybackPosition(
    livePositionMs,
    durationMs,
    playing,
    progress.stateVersion
  );
  const bufferedUntilMs =
    durationMs > 0
      ? Math.min(durationMs, smoothPositionMs + progress.bufferedMs)
      : smoothPositionMs + progress.bufferedMs;
  const loading =
    playback.state === "resolving" || playback.state === "buffering";
  const seekPositionMs = seekValue;
  const progressValue = seekValue ?? smoothPositionMs;

  useEffect(() => {
    seekStartStateVersion.current = null;
    lastCommittedValue.current = null;
    setSeekValue(null);
    setSeekCommitted(false);
  }, [playback.track?.nativeId, playback.track?.source]);

  useEffect(() => {
    if (!seekCommitted || seekValue === null || seekPositionMs === null) return;
    if (
      playbackFailure ||
      playback.state === "idle" ||
      playback.state === "error"
    ) {
      seekStartStateVersion.current = null;
      lastCommittedValue.current = null;
      setSeekValue(null);
      setSeekCommitted(false);
      return;
    }
    if (
      seekStartStateVersion.current !== null &&
      progress.stateVersion !== seekStartStateVersion.current &&
      progress.stateVersion === playback.stateVersion &&
      Math.abs(progress.positionMs - seekPositionMs) <= 500
    ) {
      seekStartStateVersion.current = null;
      lastCommittedValue.current = null;
      setSeekValue(null);
      setSeekCommitted(false);
    }
  }, [
    playback.state,
    playback.stateVersion,
    playbackFailure,
    progress.positionMs,
    progress.stateVersion,
    seekCommitted,
    seekPositionMs,
    seekValue,
  ]);

  return (
    <div className="text-muted-foreground flex w-full items-center gap-2 text-xs tabular-nums">
      <span>{formatDuration(seekPositionMs ?? livePositionMs)}</span>
      <Slider
        aria-label={t("Music.player.progress")}
        value={[progressValue]}
        bufferedValue={bufferedUntilMs}
        loading={loading}
        transformProgress
        onValueChange={([value]) => {
          if (lastCommittedValue.current === value) {
            lastCommittedValue.current = null;
            return;
          }
          lastCommittedValue.current = null;
          setSeekCommitted(false);
          setSeekValue(value);
        }}
        onValueCommit={([value]) => {
          seekStartStateVersion.current = playback.stateVersion;
          lastCommittedValue.current = value;
          setSeekCommitted(true);
          setSeekValue(value);
          void runPlaybackCommand(() => seekPlayback(value));
        }}
        max={durationMs}
        step={PLAYER_SEEK_STEP_MS}
        disabled={!hasTrack || durationMs === 0}
        className="h-3 flex-1"
      />
      <span>{formatDuration(durationMs)}</span>
    </div>
  );
}
