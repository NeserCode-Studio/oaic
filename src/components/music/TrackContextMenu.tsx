import {
  useState,
  type MouseEvent as ReactMouseEvent,
  type ReactNode,
} from "react";
import { Download, ListEnd, ListMusic, ListPlus } from "lucide-react";

import { SaveToLocalPlaylistDialog } from "@/components/music/LocalPlaylistDialogs";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { useI18n, useToast } from "@/composables";
import { addTrackToQueue, asAppError, startDownload } from "@/lib/music-api";
import { runPlaybackCommand, usePlayback } from "@/lib/playback-store";
import type { Track } from "@/shared/music";

const INTERACTIVE_CONTROL_SELECTOR = [
  "button",
  "a",
  "input",
  "select",
  "textarea",
  "label",
  '[role="button"]',
  '[role="checkbox"]',
  '[role="radio"]',
  '[role="switch"]',
  '[role="slider"]',
  '[role="tab"]',
  '[role="option"]',
  '[contenteditable="true"]',
].join(",");

export function TrackContextMenu({
  track,
  children,
}: {
  track: Track;
  children: ReactNode;
}) {
  const { t } = useI18n();
  const toast = useToast({ duration: 2500 });
  const { queue } = usePlayback();
  const [playlistOpen, setPlaylistOpen] = useState(false);
  const nextIndex =
    queue.currentIndex === null
      ? 0
      : Math.min(queue.currentIndex + 1, queue.items.length);

  const suppressNestedControlContextMenu = (
    event: ReactMouseEvent<HTMLElement>
  ) => {
    const target = event.target;
    if (!(target instanceof Element)) return;
    const control = target.closest(INTERACTIVE_CONTROL_SELECTOR);
    if (!control || control.hasAttribute("data-track-context-menu-surface")) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
  };

  const download = async () => {
    try {
      await startDownload(track, "lossless");
      toast.success("Music.downloads.started");
    } catch (reason) {
      toast.error("Music.downloads.failed", {
        description: asAppError(reason).code,
      });
    }
  };

  return (
    <>
      <ContextMenu>
        <ContextMenuTrigger
          asChild
          onContextMenuCapture={suppressNestedControlContextMenu}
        >
          {children}
        </ContextMenuTrigger>
        <ContextMenuContent>
          <ContextMenuSub>
            <ContextMenuSubTrigger>
              <ListPlus />
              {t("Music.track.add")}
            </ContextMenuSubTrigger>
            <ContextMenuSubContent>
              <ContextMenuItem
                onSelect={() =>
                  void runPlaybackCommand(() =>
                    addTrackToQueue(track, nextIndex)
                  )
                }
              >
                <ListEnd />
                {t("Music.track.playNext")}
              </ContextMenuItem>
              <ContextMenuItem
                onSelect={() =>
                  void runPlaybackCommand(() => addTrackToQueue(track))
                }
              >
                <ListPlus />
                {t("Music.track.addToQueue")}
              </ContextMenuItem>
              <ContextMenuSeparator />
              <ContextMenuItem onSelect={() => setPlaylistOpen(true)}>
                <ListMusic />
                {t("Music.localPlaylists.add")}
              </ContextMenuItem>
            </ContextMenuSubContent>
          </ContextMenuSub>
          <ContextMenuSeparator />
          <ContextMenuItem onSelect={() => void download()}>
            <Download />
            {t("Music.track.download")}
          </ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>
      {playlistOpen ? (
        <SaveToLocalPlaylistDialog
          open
          onOpenChange={setPlaylistOpen}
          tracks={[track]}
        />
      ) : null}
    </>
  );
}
