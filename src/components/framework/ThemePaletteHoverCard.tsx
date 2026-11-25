import { Check, Palette } from "lucide-react";

import {
  HoverCard,
  HoverCardContent,
  HoverCardTrigger,
} from "@/components/ui/hover-card";
import { useI18n } from "@/composables";
import { ThemeContext } from "@/contexts/theme";
import { cn } from "@/lib/utils";
import type { ThemePalette } from "@/shared";
import { useContext } from "react";

import { ThemeModeIcon } from "./ThemeModeIcon";

const PALETTES: { value: ThemePalette; labelKey: string }[] = [
  { value: "neutral", labelKey: "Settings.items.theme.palette.neutral" },
  { value: "ember", labelKey: "Settings.items.theme.palette.ember" },
  { value: "jade", labelKey: "Settings.items.theme.palette.jade" },
  { value: "aurora", labelKey: "Settings.items.theme.palette.aurora" },
];

export default function ThemePaletteHoverCard() {
  const { t } = useI18n();
  const { theme, setThemeMode, palette, setPalette } = useContext(ThemeContext);

  return (
    <HoverCard openDelay={250} closeDelay={150}>
      <HoverCardTrigger asChild>
        <button
          type="button"
          className="titlebar-op focus-visible:ring-ring focus-visible:ring-2 focus-visible:outline-none focus-visible:ring-inset"
          aria-label={t("Titlebar.operations.theme.tooltip")}
          onMouseUp={() => setThemeMode(theme === "dark" ? "light" : "dark")}
        >
          <ThemeModeIcon />
        </button>
      </HoverCardTrigger>
      <HoverCardContent align="end" sideOffset={6} className="w-56 p-3">
        <div className="flex items-center gap-2">
          <Palette className="text-muted-foreground size-4 shrink-0" />
          <div className="min-w-0">
            <p className="text-sm font-semibold">
              {t("Settings.items.theme.palette.title")}
            </p>
            <p className="text-muted-foreground truncate text-xs">
              {t("Settings.items.theme.palette.description")}
            </p>
          </div>
        </div>
        <div className="mt-3 grid grid-cols-4 gap-2">
          {PALETTES.map((item) => {
            const selected = palette === item.value;
            return (
              <button
                key={item.value}
                type="button"
                aria-label={t(item.labelKey)}
                aria-pressed={selected}
                onClick={() => setPalette(item.value)}
                className={cn(
                  "bg-background focus-visible:ring-ring flex size-9 items-center justify-center rounded-md border-2 border-transparent text-white outline-none focus-visible:ring-2 focus-visible:ring-offset-2",
                  selected && "border-ring"
                )}
              >
                <span
                  className={cn(
                    "flex size-6 items-center justify-center rounded-sm",
                    `theme-swatch-${item.value}`
                  )}
                >
                  {selected ? <Check className="size-4" /> : null}
                </span>
              </button>
            );
          })}
        </div>
      </HoverCardContent>
    </HoverCard>
  );
}
