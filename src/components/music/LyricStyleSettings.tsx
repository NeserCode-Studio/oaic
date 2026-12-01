import {
  ALargeSmall,
  AlignCenter,
  AlignLeft,
  AlignRight,
  RotateCcw,
} from "lucide-react";

import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import {
  HoverCard,
  HoverCardContent,
  HoverCardTrigger,
} from "@/components/ui/hover-card";
import { Slider } from "@/components/ui/slider";
import { Switch } from "@/components/ui/switch";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { useI18n } from "@/composables";
import {
  DEFAULT_LYRIC_STYLE_SETTINGS,
  type LyricAlignment,
  type LyricStyleSettings,
} from "@/lib/lyric-style";
import { cn } from "@/lib/utils";

export function LyricStyleControls({
  value,
  onChange,
  wordLyricsAvailable = true,
  className,
}: {
  value: LyricStyleSettings;
  onChange: (value: LyricStyleSettings) => void;
  wordLyricsAvailable?: boolean;
  className?: string;
}) {
  const { t } = useI18n();
  const update = (patch: Partial<LyricStyleSettings>) =>
    onChange({ ...value, ...patch });

  return (
    <div className={cn("space-y-4", className)}>
      <div className="flex items-center justify-between gap-4">
        <span className="text-muted-foreground text-xs">
          {t("Music.lyrics.alignment")}
        </span>
        <ToggleGroup
          type="single"
          size="sm"
          value={value.alignment}
          onValueChange={(alignment) => {
            if (alignment) {
              update({ alignment: alignment as LyricAlignment });
            }
          }}
          aria-label={t("Music.lyrics.alignment")}
          className="bg-muted/55 rounded-full p-0.5"
        >
          <ToggleGroupItem
            value="left"
            aria-label={t("Music.lyrics.alignLeft")}
            className="size-7 rounded-full px-0 first:rounded-full last:rounded-full"
          >
            <AlignLeft className="size-3.5" />
          </ToggleGroupItem>
          <ToggleGroupItem
            value="center"
            aria-label={t("Music.lyrics.alignCenter")}
            className="size-7 rounded-full px-0 first:rounded-full last:rounded-full"
          >
            <AlignCenter className="size-3.5" />
          </ToggleGroupItem>
          <ToggleGroupItem
            value="right"
            aria-label={t("Music.lyrics.alignRight")}
            className="size-7 rounded-full px-0 first:rounded-full last:rounded-full"
          >
            <AlignRight className="size-3.5" />
          </ToggleGroupItem>
        </ToggleGroup>
      </div>

      <div>
        <div className="flex items-center justify-between gap-4">
          <span className="text-muted-foreground text-xs">
            {t("Music.lyrics.fontSize")}
          </span>
          <output className="text-xs tabular-nums">{value.fontSize}px</output>
        </div>
        <Slider
          className="mt-2"
          min={22}
          max={44}
          step={2}
          value={[value.fontSize]}
          aria-label={t("Music.lyrics.fontSize")}
          onValueChange={([fontSize]) => update({ fontSize })}
        />
      </div>

      <div>
        <div className="flex items-center justify-between gap-4">
          <span className="text-muted-foreground text-xs">
            {t("Music.lyrics.rowSpacing")}
          </span>
          <output className="text-xs tabular-nums">{value.rowSpacing}px</output>
        </div>
        <Slider
          className="mt-2"
          min={4}
          max={32}
          step={2}
          value={[value.rowSpacing]}
          aria-label={t("Music.lyrics.rowSpacing")}
          onValueChange={([rowSpacing]) => update({ rowSpacing })}
        />
      </div>

      <div className="flex items-center justify-between gap-4">
        <div className="min-w-0">
          <div className="text-xs font-medium">
            {t("Music.lyrics.wordByWord")}
          </div>
          <p className="text-muted-foreground mt-1 text-[11px] leading-4">
            {wordLyricsAvailable
              ? t("Music.lyrics.wordByWordAvailable")
              : t("Music.lyrics.wordByWordUnavailable")}
          </p>
        </div>
        <Switch
          checked={value.wordByWord && wordLyricsAvailable}
          disabled={!wordLyricsAvailable}
          aria-label={t("Music.lyrics.wordByWord")}
          onCheckedChange={(wordByWord) => update({ wordByWord })}
        />
      </div>

      <div className="flex items-center justify-between gap-4">
        <div className="min-w-0">
          <div className="text-xs font-medium">
            {t("Music.lyrics.activeCharacterScale")}
          </div>
          <p className="text-muted-foreground mt-1 text-[11px] leading-4">
            {t("Music.lyrics.activeCharacterScaleDescription")}
          </p>
        </div>
        <Switch
          checked={value.activeCharacterScale}
          disabled={!wordLyricsAvailable || !value.wordByWord}
          aria-label={t("Music.lyrics.activeCharacterScale")}
          onCheckedChange={(activeCharacterScale) =>
            update({ activeCharacterScale })
          }
        />
      </div>
    </div>
  );
}

export function LyricStyleHoverCard({
  value,
  onChange,
  wordLyricsAvailable,
}: {
  value: LyricStyleSettings;
  onChange: (value: LyricStyleSettings) => void;
  wordLyricsAvailable: boolean;
}) {
  const { t } = useI18n();

  return (
    <HoverCard openDelay={120} closeDelay={280}>
      <HoverCardTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="bg-background/20 text-foreground/55 hover:bg-background/35 hover:text-foreground size-8 rounded-full backdrop-blur-md"
          aria-label={t("Music.lyrics.style")}
          title={t("Music.lyrics.style")}
        >
          <ALargeSmall className="size-4" />
        </Button>
      </HoverCardTrigger>
      <HoverCardContent
        align="end"
        sideOffset={8}
        className="bg-popover/95 w-80 border-0 p-4 shadow-2xl backdrop-blur-xl"
      >
        <div className="flex items-center justify-between gap-3">
          <span className="text-sm font-medium">{t("Music.lyrics.style")}</span>
          <Tooltip content={t("Music.lyrics.resetStyle")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-8"
              aria-label={t("Music.lyrics.resetStyle")}
              onClick={() => onChange(DEFAULT_LYRIC_STYLE_SETTINGS)}
            >
              <RotateCcw className="size-4" />
            </Button>
          </Tooltip>
        </div>

        <LyricStyleControls
          className="mt-4"
          value={value}
          onChange={onChange}
          wordLyricsAvailable={wordLyricsAvailable}
        />
      </HoverCardContent>
    </HoverCard>
  );
}
