import { useEffect, useRef, useState } from "react";
import { Volume2, VolumeX } from "lucide-react";

import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import {
  HoverCard,
  HoverCardContent,
  HoverCardTrigger,
} from "@/components/ui/hover-card";
import { Slider } from "@/components/ui/slider";
import { useI18n } from "@/composables";
import { changePlaybackVolume } from "@/lib/playback-store";

export function PlayerVolume({ volume }: { volume: number }) {
  const { t } = useI18n();
  const [value, setValue] = useState(() => Math.round(volume * 100));
  const lastAudible = useRef(value > 0 ? value : 70);

  useEffect(() => {
    const next = Math.round(volume * 100);
    setValue(next);
    if (next > 0) lastAudible.current = next;
  }, [volume]);

  const update = (next: number) => {
    setValue(next);
    if (next > 0) lastAudible.current = next;
  };
  const commit = (next: number) => {
    update(next);
    void changePlaybackVolume(next / 100);
  };
  const toggleMute = () => {
    commit(value > 0 ? 0 : lastAudible.current || 70);
  };
  const icon = value === 0 ? <VolumeX /> : <Volume2 />;
  const muteLabel = t(
    value === 0 ? "Music.player.unmute" : "Music.player.mute"
  );

  return (
    <>
      <div className="hidden items-center gap-1 min-[901px]:flex">
        <Tooltip content={muteLabel}>
          <span className="inline-flex">
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-8"
              aria-label={muteLabel}
              onClick={toggleMute}
            >
              {icon}
            </Button>
          </span>
        </Tooltip>
        <Slider
          aria-label={t("Music.player.volume")}
          value={[value]}
          onValueChange={([next]) => update(next)}
          onValueCommit={([next]) => commit(next)}
          max={100}
          className="mr-2 w-20 xl:w-24"
        />
      </div>

      <div className="min-[901px]:hidden">
        <HoverCard openDelay={100} closeDelay={200}>
          <Tooltip content={t("Music.player.volume")}>
            <HoverCardTrigger asChild>
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="size-8"
                aria-label={t("Music.player.volume")}
              >
                {icon}
              </Button>
            </HoverCardTrigger>
          </Tooltip>
          <HoverCardContent
            side="top"
            align="end"
            sideOffset={12}
            className="w-48 p-2"
          >
            <div className="flex items-center gap-1.5">
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="size-7 shrink-0"
                aria-label={muteLabel}
                title={muteLabel}
                onClick={toggleMute}
              >
                {icon}
              </Button>
              <Slider
                aria-label={t("Music.player.volume")}
                value={[value]}
                onValueChange={([next]) => update(next)}
                onValueCommit={([next]) => commit(next)}
                max={100}
                className="min-w-0 flex-1"
              />
              <span className="text-muted-foreground w-9 shrink-0 text-right text-[11px] tabular-nums">
                {value}%
              </span>
            </div>
          </HoverCardContent>
        </HoverCard>
      </div>
    </>
  );
}
