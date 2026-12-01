import { useSyncExternalStore } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import {
  getPlaybackSnapshot,
  getQueueSnapshot,
  nextTrack,
  pausePlayback,
  playQueueItem,
  previousTrack,
  resumePlayback,
  setPlaybackVolume,
} from "@/lib/music-api";
import {
  MUSIC_EVENTS,
  MUSIC_UI_EVENTS,
  type AppError,
  type PlaybackProgressEvent,
  type PlaybackSnapshot,
  type PlaybackStateEvent,
  type QueueChangedEvent,
  type QueueSnapshot,
  type VersionedEvent,
} from "@/shared/music";

interface PlaybackControl {
  playback: PlaybackSnapshot;
  queue: QueueSnapshot;
  ready: boolean;
  error: AppError | null;
  volume: number;
}

const emptyPlayback: PlaybackSnapshot = {
  version: 0,
  stateVersion: 0,
  commandVersion: 0,
  state: "idle",
  track: null,
  error: null,
  positionMs: 0,
  durationMs: 0,
};

const emptyQueue: QueueSnapshot = {
  revision: 0,
  items: [],
  currentIndex: null,
  positionMs: 0,
  mode: "sequential",
  nextQueueId: 1,
};

let control: PlaybackControl = {
  playback: emptyPlayback,
  queue: emptyQueue,
  ready: false,
  error: null,
  volume: 0.7,
};
let progress: PlaybackProgressEvent = {
  stateVersion: 0,
  positionMs: 0,
  durationMs: 0,
  bufferedMs: 0,
};
let started = false;
let queueRefresh = Promise.resolve();
const controlListeners = new Set<() => void>();
const progressListeners = new Set<() => void>();
type PlaybackProgressValue = string | number | boolean | null;

function setControl(next: PlaybackControl) {
  control = next;
  for (const listener of controlListeners) listener();
}

function setProgress(next: PlaybackProgressEvent) {
  progress = next;
  for (const listener of progressListeners) listener();
}

function applyPlayback(snapshot: PlaybackSnapshot) {
  if (snapshot.version < control.playback.version) return;
  setControl({ ...control, playback: snapshot, ready: true, error: null });
  setProgress({
    stateVersion: snapshot.stateVersion,
    positionMs: snapshot.positionMs,
    durationMs: snapshot.durationMs,
    bufferedMs: 0,
  });
}

function applyQueue(queue: QueueSnapshot) {
  if (queue.revision < control.queue.revision) return;
  setControl({ ...control, queue, ready: true, error: null });
}

function refreshQueue() {
  queueRefresh = queueRefresh.then(async () => {
    try {
      applyQueue(await getQueueSnapshot());
    } catch (reason) {
      setControl({ ...control, error: playbackError(reason) });
    }
  });
}

function start() {
  if (started) return;
  started = true;
  const pending: Promise<UnlistenFn>[] = [];
  pending.push(
    listen<VersionedEvent<PlaybackStateEvent>>(
      MUSIC_EVENTS.playbackState,
      ({ payload: event }) => {
        if (event.version <= control.playback.version) return;
        const wasPlaying = control.playback.state === "playing";
        const trackChanged =
          event.payload.track?.source !== control.playback.track?.source ||
          event.payload.track?.nativeId !== control.playback.track?.nativeId;
        const playback = {
          ...control.playback,
          version: event.version,
          stateVersion: event.version,
          state: event.payload.state,
          track: event.payload.track,
          error: event.payload.error,
          positionMs: trackChanged ? 0 : progress.positionMs,
          durationMs: trackChanged ? 0 : progress.durationMs,
        };
        setControl({ ...control, playback, ready: true, error: null });
        setProgress({
          stateVersion: event.version,
          positionMs: playback.positionMs,
          durationMs: playback.durationMs,
          bufferedMs: 0,
        });
        if (
          event.payload.state === "playing" &&
          (trackChanged || !wasPlaying)
        ) {
          window.dispatchEvent(new Event(MUSIC_UI_EVENTS.recentPlayed));
        }
      }
    )
  );
  pending.push(
    listen<VersionedEvent<PlaybackProgressEvent>>(
      MUSIC_EVENTS.playbackProgress,
      ({ payload: event }) => {
        if (
          event.version <= control.playback.version ||
          event.payload.stateVersion !== control.playback.stateVersion
        ) {
          return;
        }
        control = {
          ...control,
          playback: { ...control.playback, version: event.version },
        };
        setProgress(event.payload);
      }
    )
  );
  pending.push(
    listen<VersionedEvent<QueueChangedEvent>>(
      MUSIC_EVENTS.queueChanged,
      ({ payload: event }) => {
        if (event.payload.revision > control.queue.revision) refreshQueue();
      }
    )
  );
  void Promise.all(pending)
    .then(getPlaybackSnapshot)
    .then((snapshot) => {
      setControl({ ...control, volume: snapshot.volume, ready: true });
      applyPlayback(snapshot.playback);
      applyQueue(snapshot.queue);
    })
    .catch((reason) => {
      setControl({ ...control, ready: true, error: playbackError(reason) });
    });
}

function playbackError(reason: unknown): AppError {
  if (typeof reason === "object" && reason !== null && "code" in reason) {
    return reason as AppError;
  }
  return {
    code: "playback_command_failed",
    kind: "internal",
    message: "Playback command failed",
    retryable: true,
    provider: null,
  };
}

function subscribeControl(listener: () => void) {
  start();
  controlListeners.add(listener);
  return () => controlListeners.delete(listener);
}

function subscribeProgress(listener: () => void) {
  start();
  progressListeners.add(listener);
  return () => progressListeners.delete(listener);
}

export function usePlayback() {
  return useSyncExternalStore(
    subscribeControl,
    () => control,
    () => control
  );
}

export function usePlaybackProgress() {
  return useSyncExternalStore(
    subscribeProgress,
    () => progress,
    () => progress
  );
}

export function usePlaybackProgressValue<T extends PlaybackProgressValue>(
  selector: (progress: PlaybackProgressEvent, playback: PlaybackSnapshot) => T
) {
  const getSnapshot = () => selector(progress, control.playback);
  return useSyncExternalStore(subscribeProgress, getSnapshot, getSnapshot);
}

export function runPlaybackCommand(command: () => Promise<unknown>) {
  return command().catch((reason: unknown) => {
    setControl({ ...control, error: playbackError(reason) });
  });
}

export async function changePlaybackVolume(volume: number) {
  try {
    const applied = await setPlaybackVolume(volume);
    setControl({ ...control, volume: applied, error: null });
  } catch (reason) {
    setControl({ ...control, error: playbackError(reason) });
  }
}

export function togglePlayback(snapshot: PlaybackControl) {
  if (["playing", "resolving", "buffering"].includes(snapshot.playback.state)) {
    return runPlaybackCommand(pausePlayback);
  }
  if (snapshot.playback.state === "paused") {
    return runPlaybackCommand(resumePlayback);
  }
  const index = snapshot.queue.currentIndex ?? 0;
  const item = snapshot.queue.items[index];
  return item
    ? runPlaybackCommand(() => playQueueItem(item.queueId))
    : Promise.resolve();
}

export function playNextTrack() {
  return runPlaybackCommand(() => nextTrack());
}

export function playPreviousTrack() {
  return runPlaybackCommand(() => previousTrack());
}
