import { useEffect, useState } from "react";
import {
  FolderOpen,
  FolderCog,
  Gauge,
  HardDrive,
  Loader2,
  RefreshCw,
} from "lucide-react";

import { useI18n, useToast } from "@/composables";
import { SettingItemGroup } from "@/components/SettingItems";
import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import { Slider } from "@/components/ui/slider";
import {
  chooseDownloadDirectory,
  getDownloadSettings,
  openDownloadDirectory,
  setDownloadSpeedLimit,
} from "@/lib/music-api";
import type { DownloadSettings } from "@/shared/music";

type Action = "choose" | "open" | "refresh" | null;

const BYTES_PER_MB = 1024 * 1024;
const MAX_SPEED_MB_PER_SECOND = 100;

function formatBytes(value: number) {
  if (value >= 1024 ** 3) return `${(value / 1024 ** 3).toFixed(1)} GB`;
  if (value >= 1024 ** 2) return `${(value / 1024 ** 2).toFixed(1)} MB`;
  return `${Math.max(0, Math.round(value / 1024))} KB`;
}

function speedValue(bytesPerSecond: number) {
  return bytesPerSecond === 0
    ? 0
    : Math.min(
        MAX_SPEED_MB_PER_SECOND,
        Math.round(bytesPerSecond / BYTES_PER_MB)
      );
}

export default function DownloadDirectorySetting({
  onChanged,
  onSpeedLimitChanged,
}: {
  onChanged?: () => void;
  onSpeedLimitChanged?: () => void;
}) {
  const { t } = useI18n();
  const { success, error } = useToast({ duration: 2000 });
  const [settings, setSettings] = useState<DownloadSettings | null>(null);
  const [action, setAction] = useState<Action>(null);
  const [loading, setLoading] = useState(true);
  const [failed, setFailed] = useState(false);
  const [speed, setSpeed] = useState(0);
  const [speedSaving, setSpeedSaving] = useState(false);
  const [speedFailed, setSpeedFailed] = useState(false);

  useEffect(() => {
    let active = true;
    void getDownloadSettings()
      .then((value) => {
        if (active) {
          setSettings(value);
          setSpeed(speedValue(value.speedLimitBytesPerSecond));
        }
      })
      .catch(() => {
        if (active) setFailed(true);
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, []);

  const refresh = async () => {
    setAction("refresh");
    setFailed(false);
    try {
      const value = await getDownloadSettings();
      setSettings(value);
      setSpeed(speedValue(value.speedLimitBytesPerSecond));
    } catch {
      error("Settings.items.download-directory.error");
    } finally {
      setAction(null);
    }
  };

  const choose = async () => {
    setAction("choose");
    setFailed(false);
    try {
      const next = await chooseDownloadDirectory();
      const changed = next.directory !== settings?.directory;
      setSettings(next);
      if (changed) {
        onChanged?.();
        success("Settings.items.download-directory.success");
      }
    } catch {
      error("Settings.items.download-directory.error");
    } finally {
      setAction(null);
    }
  };

  const open = async () => {
    setAction("open");
    setFailed(false);
    try {
      await openDownloadDirectory();
    } catch {
      error("Settings.items.download-directory.error");
    } finally {
      setAction(null);
    }
  };

  const commitSpeed = async (next: number) => {
    if (loading || speedSaving) return;
    setSpeed(next);
    setSpeedSaving(true);
    setSpeedFailed(false);
    try {
      const value = await setDownloadSpeedLimit(next * BYTES_PER_MB);
      setSettings(value);
      setSpeed(speedValue(value.speedLimitBytesPerSecond));
      onSpeedLimitChanged?.();
      success("Settings.items.download-speed.success");
    } catch {
      setSpeedFailed(true);
      error("Settings.items.download-speed.error");
    } finally {
      setSpeedSaving(false);
    }
  };

  const disabled = loading || action !== null;
  const speedLabel =
    speed === 0
      ? t("Settings.items.download-speed.unlimited")
      : `${speed} MB/s`;

  return (
    <SettingItemGroup title={t("Settings.groups.downloads.title")}>
      <div className="border-border/60 bg-card hover:border-border hover:bg-accent/30 rounded-xl border p-4 transition-colors">
        <div className="flex items-start justify-between gap-4 max-[520px]:flex-col">
          <div className="stack-1 min-w-0">
            <p className="text-sm font-medium">
              {t("Settings.items.download-directory.title")}
            </p>
            <p className="text-muted-xs">
              {t("Settings.items.download-directory.description")}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={disabled}
              onClick={() => void choose()}
            >
              {action === "choose" ? (
                <Loader2 className="size-4 animate-spin" />
              ) : (
                <FolderCog className="size-4" />
              )}
              {t("Settings.items.download-directory.choose")}
            </Button>
            <Tooltip content={t("Settings.items.download-directory.open")}>
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="size-8"
                aria-label={t("Settings.items.download-directory.open")}
                disabled={disabled || !settings}
                onClick={() => void open()}
              >
                <FolderOpen className="size-4" />
              </Button>
            </Tooltip>
          </div>
        </div>
        <div className="bg-muted/40 mt-3 flex items-center gap-2 rounded-md px-3 py-2">
          <HardDrive className="text-muted-foreground size-4 shrink-0" />
          <div className="min-w-0 flex-1">
            <p
              className="truncate text-xs"
              title={settings?.directory}
              dir="ltr"
            >
              {settings?.directory ?? "-"}
            </p>
            <p className="text-muted-xs">
              {t("Settings.items.download-directory.available")}:{" "}
              {settings ? formatBytes(settings.availableBytes) : "-"}
            </p>
          </div>
          <Tooltip content={t("Settings.items.download-directory.refresh")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-8"
              aria-label={t("Settings.items.download-directory.refresh")}
              disabled={disabled}
              onClick={() => void refresh()}
            >
              <RefreshCw
                className={
                  action === "refresh" ? "size-4 animate-spin" : "size-4"
                }
              />
            </Button>
          </Tooltip>
        </div>
        {failed ? (
          <p className="text-destructive mt-2 text-xs" role="alert">
            {t("Settings.items.download-directory.error")}
          </p>
        ) : null}
      </div>

      <div className="border-border/60 bg-card hover:border-border hover:bg-accent/30 rounded-xl border p-4 transition-colors">
        <div className="flex items-start justify-between gap-4 max-[520px]:flex-col">
          <div className="stack-1 min-w-0">
            <p className="text-sm font-medium">
              {t("Settings.items.download-speed.title")}
            </p>
            <p className="text-muted-xs">
              {t("Settings.items.download-speed.description")}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <Gauge className="text-muted-foreground size-4" />
            <span className="text-sm font-medium tabular-nums">
              {speedLabel}
            </span>
          </div>
        </div>
        <div className="mt-4 flex items-center gap-3">
          <Slider
            aria-label={t("Settings.items.download-speed.title")}
            value={[speed]}
            onValueChange={([next]) => setSpeed(next)}
            onValueCommit={([next]) => void commitSpeed(next)}
            min={0}
            max={MAX_SPEED_MB_PER_SECOND}
            step={1}
            disabled={loading || speedSaving}
            className="min-w-0 flex-1"
          />
          {speedSaving ? (
            <Loader2 className="text-muted-foreground size-4 shrink-0 animate-spin" />
          ) : null}
        </div>
        {speedFailed ? (
          <p className="text-destructive mt-2 text-xs" role="alert">
            {t("Settings.items.download-speed.error")}
          </p>
        ) : null}
      </div>
    </SettingItemGroup>
  );
}
