import { useCallback, useEffect, useState } from "react";
import { Keyboard, Loader2, X } from "lucide-react";

import { useI18n, useToast } from "@/composables";
import { SettingItemGroup, SettingItemShell } from "@/components/SettingItems";
import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import {
  getGlobalShortcutSettings,
  setGlobalShortcutSettings,
} from "@/lib/system-api";
import type { GlobalShortcutSettings } from "@/shared/system";

type ShortcutAction = "playPause" | "next" | "previous";

const ACTIONS: { id: ShortcutAction; labelKey: string }[] = [
  { id: "playPause", labelKey: "Settings.items.global-shortcuts.play-pause" },
  { id: "next", labelKey: "Settings.items.global-shortcuts.next" },
  { id: "previous", labelKey: "Settings.items.global-shortcuts.previous" },
];

const MODIFIER_KEYS = new Set(["Control", "Shift", "Alt", "Meta"]);

function keyFromCode(code: string) {
  if (code.startsWith("Key")) return code.slice(3);
  if (code.startsWith("Digit")) return code.slice(5);
  if (/^F([1-9]|1[0-2])$/.test(code)) return code;
  return (
    (
      {
        Space: "Space",
        Tab: "Tab",
        ArrowUp: "Up",
        ArrowDown: "Down",
        ArrowLeft: "Left",
        ArrowRight: "Right",
        Home: "Home",
        End: "End",
        PageUp: "PageUp",
        PageDown: "PageDown",
        Insert: "Insert",
        Delete: "Delete",
        Comma: "Comma",
        Period: "Period",
        Slash: "Slash",
        Semicolon: "Semicolon",
        Quote: "Quote",
        BracketLeft: "BracketLeft",
        BracketRight: "BracketRight",
        Minus: "Minus",
        Equal: "Equal",
        Backslash: "Backslash",
        Backquote: "Backquote",
      } as Record<string, string>
    )[code] ?? null
  );
}

function shortcutFromEvent(event: KeyboardEvent) {
  const key = keyFromCode(event.code);
  if (!key) return null;
  const parts: string[] = [];
  if (event.ctrlKey) parts.push("Ctrl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  if (event.metaKey) parts.push("Win");
  parts.push(key);
  return parts.join("+");
}

export default function GlobalShortcutSetting({
  onChanged,
}: {
  onChanged?: () => void;
}) {
  const { t } = useI18n();
  const { success, error } = useToast({ duration: 2000 });
  const [settings, setSettings] = useState<GlobalShortcutSettings | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [recording, setRecording] = useState<ShortcutAction | null>(null);

  const save = useCallback(
    async (next: GlobalShortcutSettings) => {
      if (loading || saving) return;
      setSaving(true);
      try {
        const value = await setGlobalShortcutSettings(next);
        setSettings(value);
        onChanged?.();
        success("Settings.items.global-shortcuts.success");
      } catch {
        error("Settings.items.global-shortcuts.error");
      } finally {
        setSaving(false);
      }
    },
    [loading, saving, onChanged, error, success]
  );

  useEffect(() => {
    let active = true;
    void getGlobalShortcutSettings()
      .then((value) => {
        if (active) setSettings(value);
      })
      .catch(() => {
        if (active) error("Settings.items.global-shortcuts.error");
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [error]);

  useEffect(() => {
    if (!recording || !settings) return;
    const handler = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") {
        setRecording(null);
        return;
      }
      if (MODIFIER_KEYS.has(event.key)) return;
      const shortcut = shortcutFromEvent(event);
      if (!shortcut) {
        setRecording(null);
        error("Settings.items.global-shortcuts.unsupported");
        return;
      }
      const next = { ...settings, [recording]: shortcut };
      setRecording(null);
      void save(next);
    };
    window.addEventListener("keydown", handler, true);
    return () => window.removeEventListener("keydown", handler, true);
  }, [recording, settings, error, save]);

  const clear = (action: ShortcutAction) => {
    if (!settings) return;
    void save({ ...settings, [action]: null });
  };

  const disabled = loading || saving;

  return (
    <SettingItemGroup
      title={t("Settings.groups.shortcuts.title")}
      description={t("Settings.groups.shortcuts.description")}
    >
      <SettingItemShell
        title={t("Settings.items.global-shortcuts.title")}
        description={t("Settings.items.global-shortcuts.description")}
      >
        <Switch
          checked={settings?.enabled ?? false}
          disabled={disabled}
          onCheckedChange={(checked) => {
            if (!settings) return;
            void save({ ...settings, enabled: checked });
          }}
        />
      </SettingItemShell>
      {ACTIONS.map((action) => {
        const value = settings?.[action.id];
        return (
          <SettingItemShell
            key={action.id}
            title={t(action.labelKey)}
            description={t(
              "Settings.items.global-shortcuts.action-description"
            )}
          >
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={disabled || !settings?.enabled}
              onClick={() => setRecording(action.id)}
            >
              {saving ? (
                <Loader2 className="size-4 animate-spin" />
              ) : (
                <Keyboard className="size-4" />
              )}
              {recording === action.id
                ? t("Settings.items.global-shortcuts.recording")
                : (value ?? t("Settings.items.global-shortcuts.unset"))}
            </Button>
            {value ? (
              <Tooltip content={t("Settings.items.global-shortcuts.clear")}>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  className="size-8"
                  aria-label={t("Settings.items.global-shortcuts.clear")}
                  disabled={disabled || !settings?.enabled}
                  onClick={() => clear(action.id)}
                >
                  <X className="size-4" />
                </Button>
              </Tooltip>
            ) : null}
          </SettingItemShell>
        );
      })}
    </SettingItemGroup>
  );
}
