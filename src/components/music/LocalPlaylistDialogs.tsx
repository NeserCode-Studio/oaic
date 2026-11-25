import { useEffect, useState, type FormEvent } from "react";
import { LoaderCircle, RefreshCw } from "lucide-react";
import { useLocalStorageState } from "ahooks";

import { LocalPlaylistCombobox } from "@/components/music/LocalPlaylistCombobox";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useI18n, useToast } from "@/composables";
import {
  addTracksToLocalPlaylist,
  asAppError,
  createLocalPlaylist,
  listLocalPlaylists,
  saveQueueToLocalPlaylist,
} from "@/lib/music-api";
import type { LocalPlaylist, Track } from "@/shared/music";

export function LocalPlaylistNameDialog({
  open,
  onOpenChange,
  title,
  initialName = "",
  onSubmit,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  initialName?: string;
  onSubmit: (name: string) => Promise<void>;
}) {
  const { t } = useI18n();
  const toast = useToast({ duration: 2500 });
  const [name, setName] = useState(initialName);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) setName(initialName);
  }, [initialName, open]);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!name.trim() || busy) return;
    setBusy(true);
    try {
      await onSubmit(name.trim());
      onOpenChange(false);
    } catch {
      toast.error("Music.localPlaylists.failed");
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(nextOpen) => {
        if (!busy) onOpenChange(nextOpen);
      }}
    >
      <DialogContent className="sm:max-w-md">
        <form className="flex flex-col gap-4" onSubmit={submit}>
          <DialogHeader>
            <DialogTitle>{title}</DialogTitle>
            <DialogDescription>
              {t("Music.localPlaylists.nameDescription")}
            </DialogDescription>
          </DialogHeader>
          <div className="flex flex-col gap-2">
            <Label htmlFor="local-playlist-name">
              {t("Music.localPlaylists.name")}
            </Label>
            <Input
              id="local-playlist-name"
              value={name}
              maxLength={80}
              autoFocus
              disabled={busy}
              onChange={(event) => setName(event.target.value)}
            />
          </div>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={() => onOpenChange(false)}
            >
              {t("Music.localPlaylists.cancel")}
            </Button>
            <Button type="submit" disabled={busy || !name.trim()}>
              {busy ? <LoaderCircle className="animate-spin" /> : null}
              {t("Music.localPlaylists.confirm")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function SaveToLocalPlaylistDialog({
  open,
  onOpenChange,
  tracks,
  queue = false,
  onSaved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  tracks?: Track[];
  queue?: boolean;
  onSaved?: () => void;
}) {
  const { t } = useI18n();
  const toast = useToast({ duration: 2500 });
  const [recentIds, setRecentIds] = useLocalStorageState<string[]>(
    "local-playlist-combobox-history",
    { defaultValue: [] }
  );
  const [playlists, setPlaylists] = useState<LocalPlaylist[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadFailed, setLoadFailed] = useState(false);
  const [reload, setReload] = useState(0);
  const [playlistId, setPlaylistId] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    let active = true;
    setLoading(true);
    setLoadFailed(false);
    setName("");
    void listLocalPlaylists()
      .then((items) => {
        if (!active) return;
        setPlaylists(items);
        const preferred =
          recentIds?.find((id) => items.some((item) => item.id === id)) ??
          items[0]?.id ??
          "";
        setPlaylistId(preferred);
      })
      .catch(() => {
        if (active) setLoadFailed(true);
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [open, reload, recentIds]);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy || loading || loadFailed) return;
    const existing = name ? null : playlistId;
    const newName = name.trim() || null;
    if ((existing === null && !newName) || (existing !== null && !existing)) {
      return;
    }
    setBusy(true);
    try {
      let saved: LocalPlaylist;
      if (queue) {
        saved = await saveQueueToLocalPlaylist(existing, newName);
      } else if (tracks?.length) {
        if (existing) {
          saved = await addTracksToLocalPlaylist(existing, tracks);
        } else if (newName) {
          const playlist = await createLocalPlaylist(newName);
          saved = await addTracksToLocalPlaylist(playlist.id, tracks);
        } else {
          return;
        }
      } else {
        return;
      }
      setRecentIds((current) =>
        [saved.id, ...(current ?? []).filter((id) => id !== saved.id)].slice(
          0,
          5
        )
      );
      toast.success(
        queue ? "Music.localPlaylists.queueSaved" : "Music.localPlaylists.added"
      );
      onOpenChange(false);
      onSaved?.();
    } catch (reason) {
      const error = asAppError(reason);
      toast.error("Music.localPlaylists.failed", {
        description: error.code,
      });
    } finally {
      setBusy(false);
    }
  }

  const invalid = name ? !name.trim() || name.trim().length > 80 : !playlistId;

  return (
    <Dialog
      open={open}
      onOpenChange={(nextOpen) => {
        if (!busy) onOpenChange(nextOpen);
      }}
    >
      <DialogContent className="sm:max-w-md">
        <form className="flex flex-col gap-4" onSubmit={submit}>
          <DialogHeader>
            <DialogTitle>
              {queue
                ? t("Music.localPlaylists.saveQueue")
                : t("Music.localPlaylists.add")}
            </DialogTitle>
            <DialogDescription>
              {queue
                ? t("Music.localPlaylists.saveQueueDescription")
                : t("Music.localPlaylists.addDescription")}
            </DialogDescription>
          </DialogHeader>
          {loading ? (
            <div className="flex min-h-24 items-center justify-center">
              <LoaderCircle
                className="text-muted-foreground size-5 animate-spin"
                aria-label={t("Music.detail.loading")}
              />
            </div>
          ) : loadFailed ? (
            <div className="flex min-h-24 flex-col items-center justify-center gap-3">
              <p className="text-muted-foreground text-sm">
                {t("Music.localPlaylists.failed")}
              </p>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => setReload((value) => value + 1)}
              >
                <RefreshCw />
                {t("Music.search.retry")}
              </Button>
            </div>
          ) : (
            <LocalPlaylistCombobox
              playlists={playlists}
              recentIds={recentIds ?? []}
              value={playlistId}
              createName={name}
              disabled={busy}
              onSelect={(id) => {
                setPlaylistId(id);
                setName("");
              }}
              onCreate={(newName) => {
                setPlaylistId("");
                setName(newName);
              }}
            />
          )}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={() => onOpenChange(false)}
            >
              {t("Music.localPlaylists.cancel")}
            </Button>
            <Button
              type="submit"
              disabled={busy || loading || loadFailed || invalid}
            >
              {busy ? <LoaderCircle className="animate-spin" /> : null}
              {queue
                ? t("Music.localPlaylists.save")
                : t("Music.localPlaylists.add")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
