import { useState } from "react";
import { ListPlus } from "lucide-react";

import { SaveToLocalPlaylistDialog } from "@/components/music/LocalPlaylistDialogs";
import { QueueList } from "@/components/music/QueueList";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { clearPlaybackQueue } from "@/lib/music-api";
import { runPlaybackCommand, usePlayback } from "@/lib/playback-store";

import { useI18n } from "@/composables";
import { MusicPage } from "./MusicPage";

export default function MusicQueue() {
  const { t } = useI18n();
  const { queue } = usePlayback();
  const [saveOpen, setSaveOpen] = useState(false);

  return (
    <MusicPage
      title={t("Music.queue.title")}
      actions={
        <div className="flex items-center gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={queue.items.length === 0}
            onClick={() => setSaveOpen(true)}
          >
            <ListPlus />
            {t("Music.localPlaylists.saveQueue")}
          </Button>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={queue.items.length === 0}
            onClick={() => void runPlaybackCommand(clearPlaybackQueue)}
          >
            {t("Music.queue.clear")}
          </Button>
        </div>
      }
    >
      <section className="overflow-hidden rounded-md border">
        {queue.items.length > 0 ? (
          <ScrollArea className="max-h-[calc(100vh-15rem)]">
            <QueueList />
          </ScrollArea>
        ) : (
          <QueueList />
        )}
      </section>
      <SaveToLocalPlaylistDialog
        open={saveOpen}
        onOpenChange={setSaveOpen}
        queue
      />
    </MusicPage>
  );
}
