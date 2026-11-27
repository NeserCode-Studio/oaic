import { useState } from "react";
import { Check, ChevronsUpDown, ListMusic, Plus } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { useI18n } from "@/composables";
import { cn } from "@/lib/utils";
import type { LocalPlaylist } from "@/shared/music";

export function LocalPlaylistCombobox({
  playlists,
  recentIds,
  value,
  createName,
  disabled,
  onSelect,
  onCreate,
}: {
  playlists: LocalPlaylist[];
  recentIds: string[];
  value: string;
  createName: string;
  disabled?: boolean;
  onSelect: (playlistId: string) => void;
  onCreate: (name: string) => void;
}) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const selected = playlists.find((playlist) => playlist.id === value);
  const recent = recentIds
    .map((id) => playlists.find((playlist) => playlist.id === id))
    .filter((playlist): playlist is LocalPlaylist => Boolean(playlist));
  const recentIdSet = new Set(recent.map((playlist) => playlist.id));
  const others = playlists.filter((playlist) => !recentIdSet.has(playlist.id));
  const newName = query.trim();

  function choose(playlistId: string) {
    onSelect(playlistId);
    setOpen(false);
    setQuery("");
  }

  function renderItem(playlist: LocalPlaylist) {
    return (
      <CommandItem
        key={playlist.id}
        value={`${playlist.name} ${playlist.id}`}
        onSelect={() => choose(playlist.id)}
      >
        <ListMusic />
        <span className="min-w-0 flex-1 truncate">{playlist.name}</span>
        <span className="text-muted-foreground text-xs tabular-nums">
          {playlist.trackCount}
        </span>
        <Check
          className={cn(
            "size-4",
            value === playlist.id && !createName ? "opacity-100" : "opacity-0"
          )}
        />
      </CommandItem>
    );
  }

  return (
    <Popover
      open={open}
      onOpenChange={(nextOpen) => {
        setOpen(nextOpen);
        if (!nextOpen) setQuery("");
      }}
    >
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="outline"
          role="combobox"
          aria-expanded={open}
          aria-haspopup="listbox"
          aria-label={t("Music.localPlaylists.destination")}
          disabled={disabled}
          className="h-9 w-full min-w-0 justify-between gap-2 font-normal"
        >
          <span className="flex min-w-0 items-center gap-2">
            {createName ? <Plus className="size-4 shrink-0" /> : null}
            <span className="truncate">
              {createName
                ? t("Music.localPlaylists.createNamed").replace(
                    "{name}",
                    createName
                  )
                : selected
                  ? `${selected.name} (${selected.trackCount})`
                  : t("Music.localPlaylists.searchOrCreate")}
            </span>
          </span>
          <ChevronsUpDown className="text-muted-foreground size-4 shrink-0" />
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="start"
        className="w-[var(--radix-popover-trigger-width)] max-w-[calc(100vw-2rem)] p-0"
      >
        <Command>
          <CommandInput
            value={query}
            onValueChange={setQuery}
            placeholder={t("Music.localPlaylists.searchOrCreate")}
            maxLength={80}
            autoFocus
          />
          <CommandList>
            <CommandEmpty>{t("Music.localPlaylists.noMatches")}</CommandEmpty>
            {newName ? (
              <CommandGroup>
                <CommandItem
                  value={`create ${newName}`}
                  onSelect={() => {
                    onCreate(newName);
                    setOpen(false);
                    setQuery("");
                  }}
                >
                  <Plus />
                  <span className="truncate">
                    {t("Music.localPlaylists.createNamed").replace(
                      "{name}",
                      newName
                    )}
                  </span>
                </CommandItem>
              </CommandGroup>
            ) : null}
            {recent.length ? (
              <CommandGroup heading={t("Music.localPlaylists.recent")}>
                {recent.map(renderItem)}
              </CommandGroup>
            ) : null}
            {others.length ? (
              <CommandGroup heading={t("Music.localPlaylists.all")}>
                {others.map(renderItem)}
              </CommandGroup>
            ) : null}
          </CommandList>
        </Command>
      </PopoverContent>
    </Popover>
  );
}
