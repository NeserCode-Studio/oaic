import { useEffect, useRef, useState } from "react";
import { LoaderCircle, Search, X } from "lucide-react";

import { useI18n } from "@/composables";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/framework/Tooltip";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import type { MusicSource } from "@/shared/music";
import { ProviderLogo } from "./ProviderLogo";

export default function SearchControls({
  query,
  onQueryChange,
  source,
  onSourceChange,
  loading,
}: {
  query: string;
  onQueryChange: (query: string) => void;
  source: MusicSource | "all";
  onSourceChange: (source: MusicSource | "all") => void;
  loading: boolean;
}) {
  const { t } = useI18n();
  const [draft, setDraft] = useState(query);
  const composing = useRef(false);
  const lastEmitted = useRef(query);

  useEffect(() => {
    if (!composing.current) {
      setDraft(query);
      lastEmitted.current = query;
    }
  }, [query]);

  const emitQuery = (value: string) => {
    if (lastEmitted.current === value) return;
    lastEmitted.current = value;
    onQueryChange(value);
  };

  return (
    <div className="flex w-full max-w-md min-w-0 gap-2">
      <div className="relative min-w-0 flex-1">
        {loading ? (
          <LoaderCircle className="text-muted-foreground pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 animate-spin" />
        ) : (
          <Search className="text-muted-foreground pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2" />
        )}
        <Input
          type="search"
          value={draft}
          onCompositionStart={() => {
            composing.current = true;
          }}
          onCompositionEnd={(event) => {
            composing.current = false;
            const value = event.currentTarget.value;
            setDraft(value);
            emitQuery(value);
          }}
          onChange={(event) => {
            const value = event.target.value;
            setDraft(value);
            const nativeEvent = event.nativeEvent;
            const isComposing =
              nativeEvent instanceof InputEvent && nativeEvent.isComposing;
            if (!composing.current && !isComposing) {
              emitQuery(value);
            }
          }}
          placeholder={t("Music.search.placeholder")}
          aria-label={t("Music.nav.search")}
          className="h-10 pr-9 pl-9 [&::-webkit-search-cancel-button]:hidden"
        />
        {draft ? (
          <Tooltip content={t("Music.search.clear")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="absolute top-1/2 right-1 size-8 -translate-y-1/2"
              aria-label={t("Music.search.clear")}
              onClick={() => {
                setDraft("");
                emitQuery("");
              }}
            >
              <X />
            </Button>
          </Tooltip>
        ) : null}
      </div>
      <ToggleGroup
        type="multiple"
        variant="outline"
        size="lg"
        value={source === "all" ? ["netease", "qq"] : [source]}
        onValueChange={(values) => {
          if (values.length === 0) return;
          onSourceChange(
            values.length === 2 ? "all" : (values[0] as MusicSource)
          );
        }}
        aria-label={t("Music.search.source")}
        className="shrink-0"
      >
        {(["netease", "qq"] as const).map((provider) => {
          const label = t(`Music.source.${provider}`);
          return (
            <Tooltip key={provider} content={label}>
              <ToggleGroupItem
                value={provider}
                aria-label={label}
                className="data-[state=on]:bg-foreground/10 data-[state=on]:hover:bg-foreground/15 w-10 px-0 transition-[background-color,opacity,filter] data-[state=off]:opacity-30 data-[state=off]:grayscale data-[state=off]:hover:opacity-70"
                onContextMenu={(event) => {
                  event.preventDefault();
                  if (source !== provider) {
                    onSourceChange(provider);
                  }
                }}
              >
                <ProviderLogo source={provider} className="size-5" />
              </ToggleGroupItem>
            </Tooltip>
          );
        })}
      </ToggleGroup>
    </div>
  );
}
