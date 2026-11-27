import { useCallback, useEffect, useRef, useState } from "react";
import { RotateCcw } from "lucide-react";

import { useI18n, useToast } from "@/composables";
import { SettingItemGroup, SettingItemShell } from "@/components/SettingItems";
import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import { Slider } from "@/components/ui/slider";
import { Switch } from "@/components/ui/switch";
import {
  getAudioEffectSettings,
  setAudioEffectSettings,
} from "@/lib/music-api";
import type { AudioEffectSettings } from "@/shared/music";

type GainKey = "bassGainDb" | "midGainDb" | "trebleGainDb";

const GAINS: { key: GainKey; labelKey: string }[] = [
  { key: "bassGainDb", labelKey: "Settings.items.audio-effects.bass" },
  { key: "midGainDb", labelKey: "Settings.items.audio-effects.mid" },
  { key: "trebleGainDb", labelKey: "Settings.items.audio-effects.treble" },
];

export default function AudioEffectSetting({
  onChanged,
}: {
  onChanged?: () => void;
}) {
  const { t } = useI18n();
  const { success, error } = useToast({ duration: 2000 });
  const [settings, setSettings] = useState<AudioEffectSettings | null>(null);
  const [loading, setLoading] = useState(true);
  const saveChain = useRef<Promise<void>>(Promise.resolve());
  const latestRequest = useRef(0);
  const errorRef = useRef(error);

  useEffect(() => {
    errorRef.current = error;
  }, [error]);

  useEffect(() => {
    let active = true;
    void getAudioEffectSettings()
      .then((value) => {
        if (active) setSettings(value);
      })
      .catch(() => {
        if (active) errorRef.current("Settings.items.audio-effects.error");
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, []);

  const save = useCallback(
    (next: AudioEffectSettings) => {
      setSettings(next);
      const request = ++latestRequest.current;
      saveChain.current = saveChain.current.then(async () => {
        try {
          const saved = await setAudioEffectSettings(next);
          if (request === latestRequest.current) setSettings(saved);
          onChanged?.();
          success("Settings.items.audio-effects.success");
        } catch {
          error("Settings.items.audio-effects.error");
        }
      });
    },
    [onChanged, error, success]
  );

  const updateGain = (key: GainKey, value: number) => {
    setSettings((current) =>
      current ? { ...current, [key]: value } : current
    );
  };
  const commitGain = (key: GainKey, value: number) => {
    if (!settings) return;
    void save({ ...settings, [key]: value });
  };
  const disabled = loading || !settings;

  return (
    <SettingItemGroup
      title={t("Settings.groups.audio-effects.title")}
      description={t("Settings.groups.audio-effects.description")}
    >
      <SettingItemShell
        title={t("Settings.items.audio-effects.gapless.title")}
        description={t("Settings.items.audio-effects.gapless.description")}
      >
        <Switch
          checked={settings?.gaplessEnabled ?? false}
          disabled={disabled}
          onCheckedChange={(checked) => {
            if (settings) void save({ ...settings, gaplessEnabled: checked });
          }}
        />
      </SettingItemShell>
      <SettingItemShell
        title={t("Settings.items.audio-effects.replay-gain.title")}
        description={t("Settings.items.audio-effects.replay-gain.description")}
      >
        <Switch
          checked={settings?.replayGainEnabled ?? false}
          disabled={disabled}
          onCheckedChange={(checked) => {
            if (settings)
              void save({ ...settings, replayGainEnabled: checked });
          }}
        />
      </SettingItemShell>
      <SettingItemShell
        title={t("Settings.items.audio-effects.normalization.title")}
        description={t(
          "Settings.items.audio-effects.normalization.description"
        )}
      >
        <Switch
          checked={settings?.normalizationEnabled ?? false}
          disabled={disabled}
          onCheckedChange={(checked) => {
            if (settings) {
              void save({ ...settings, normalizationEnabled: checked });
            }
          }}
        />
      </SettingItemShell>
      <SettingItemShell
        title={t("Settings.items.audio-effects.equalizer.title")}
        description={t("Settings.items.audio-effects.equalizer.description")}
      >
        <Tooltip content={t("Settings.items.audio-effects.reset")}>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="size-8"
            aria-label={t("Settings.items.audio-effects.reset")}
            disabled={disabled || !settings?.equalizerEnabled}
            onClick={() => {
              if (settings) {
                void save({
                  ...settings,
                  bassGainDb: 0,
                  midGainDb: 0,
                  trebleGainDb: 0,
                });
              }
            }}
          >
            <RotateCcw />
          </Button>
        </Tooltip>
        <Switch
          checked={settings?.equalizerEnabled ?? false}
          disabled={disabled}
          onCheckedChange={(checked) => {
            if (settings) void save({ ...settings, equalizerEnabled: checked });
          }}
        />
      </SettingItemShell>
      {GAINS.map((gain) => {
        const value = settings?.[gain.key] ?? 0;
        return (
          <SettingItemShell key={gain.key} title={t(gain.labelKey)}>
            <span className="text-muted-foreground w-14 text-right text-xs tabular-nums">
              {value > 0 ? "+" : ""}
              {value.toFixed(1)} dB
            </span>
            <Slider
              aria-label={t(gain.labelKey)}
              value={[value]}
              min={-12}
              max={12}
              step={0.5}
              disabled={disabled || !settings?.equalizerEnabled}
              onValueChange={([next]) => updateGain(gain.key, next)}
              onValueCommit={([next]) => commitGain(gain.key, next)}
              className="min-w-0 flex-1"
            />
          </SettingItemShell>
        );
      })}
      <SettingItemShell
        title={t("Settings.items.audio-effects.fade.title")}
        description={t("Settings.items.audio-effects.fade.description")}
      >
        <Switch
          checked={settings?.fadeEnabled ?? false}
          disabled={disabled}
          onCheckedChange={(checked) => {
            if (settings) void save({ ...settings, fadeEnabled: checked });
          }}
        />
      </SettingItemShell>
      <SettingItemShell title={t("Settings.items.audio-effects.fade.duration")}>
        <span className="text-muted-foreground w-14 text-right text-xs tabular-nums">
          {((settings?.fadeDurationMs ?? 500) / 1000).toFixed(1)} s
        </span>
        <Slider
          aria-label={t("Settings.items.audio-effects.fade.duration")}
          value={[settings?.fadeDurationMs ?? 500]}
          min={0}
          max={10000}
          step={100}
          disabled={disabled || !settings?.fadeEnabled}
          onValueChange={([next]) => {
            setSettings((current) =>
              current ? { ...current, fadeDurationMs: next } : current
            );
          }}
          onValueCommit={([next]) => {
            if (settings) void save({ ...settings, fadeDurationMs: next });
          }}
          className="min-w-0 flex-1"
        />
      </SettingItemShell>
    </SettingItemGroup>
  );
}
