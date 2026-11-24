import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { CircleAlert, RefreshCw } from "lucide-react";

import { useI18n } from "@/composables";
import { SettingItemGroup, SettingItemShell } from "@/components/SettingItems";
import { Tooltip } from "@/components/framework/Tooltip";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { getLogLevel, setLogLevel as setFrontendLogLevel } from "@/lib/logger";
import type {
  LogLevel,
  LogPage,
  LogQuery,
  LogSettings as LogSettingsData,
  RuntimeLogLevel,
} from "@/shared";

const LOG_LEVELS: LogLevel[] = ["debug", "info", "warn", "error"];
const FILTER_LEVELS: RuntimeLogLevel[] = ["trace", ...LOG_LEVELS];

function readLogs(query: LogQuery) {
  return invoke<LogPage>("read_runtime_logs", { query });
}

function displayTime(timestamp: string) {
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return timestamp;
  const time = [date.getHours(), date.getMinutes(), date.getSeconds()]
    .map((value) => String(value).padStart(2, "0"))
    .join(":");
  const offset = -date.getTimezoneOffset();
  const absoluteOffset = Math.abs(offset);
  const offsetHours = String(Math.floor(absoluteOffset / 60)).padStart(2, "0");
  const offsetMinutes = String(absoluteOffset % 60).padStart(2, "0");
  return `${time} UTC${offset < 0 ? "-" : "+"}${offsetHours}:${offsetMinutes}`;
}

export default function LogSettings({
  onLogLevelChange,
}: {
  onLogLevelChange?: () => void;
}) {
  const { t } = useI18n();
  const [level, setLevel] = useState<LogLevel>(getLogLevel);
  const [levelFilter, setLevelFilter] = useState<RuntimeLogLevel | "all">(
    "all"
  );
  const [target, setTarget] = useState("");
  const [query, setQuery] = useState("");
  const [page, setPage] = useState<LogPage>({
    entries: [],
    scanned: 0,
    truncated: false,
  });
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const requestId = useRef(0);

  useEffect(() => {
    let active = true;
    void invoke<LogSettingsData>("get_log_settings")
      .then((settings) => {
        if (!active) return;
        setLevel(settings.level);
        setFrontendLogLevel(settings.level);
      })
      .catch(() => {
        if (active) setFailed(true);
      });
    void readLogs({ limit: 100 })
      .then((result) => {
        if (active) setPage(result);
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
    const id = ++requestId.current;
    setLoading(true);
    setFailed(false);
    try {
      const result = await readLogs({
        level: levelFilter === "all" ? undefined : levelFilter,
        target: target.trim() || undefined,
        query: query.trim() || undefined,
        limit: 100,
      });
      if (id === requestId.current) setPage(result);
    } catch {
      if (id === requestId.current) setFailed(true);
    } finally {
      if (id === requestId.current) setLoading(false);
    }
  };

  const changeLevel = async (nextLevel: LogLevel) => {
    if (saving || nextLevel === level) return;
    setSaving(true);
    setFailed(false);
    try {
      const settings = await invoke<LogSettingsData>("set_runtime_log_level", {
        level: nextLevel,
      });
      setLevel(settings.level);
      setFrontendLogLevel(settings.level);
      onLogLevelChange?.();
      await refresh();
    } catch {
      setFailed(true);
    } finally {
      setSaving(false);
    }
  };

  return (
    <SettingItemGroup title={t("Settings.groups.logging.title")}>
      <SettingItemShell
        title={t("Settings.items.log-level.title")}
        description={t("Settings.items.log-level.description")}
      >
        <Select
          value={level}
          onValueChange={(value) => void changeLevel(value as LogLevel)}
          disabled={saving}
        >
          <SelectTrigger
            className="w-32"
            aria-label={t("Settings.items.log-level.title")}
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {LOG_LEVELS.map((item) => (
              <SelectItem key={item} value={item}>
                {t(`Settings.logs.level.${item}`)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </SettingItemShell>

      <section
        className="flex flex-col gap-3"
        aria-label={t("Settings.logs.title")}
      >
        <div className="flex items-center justify-between gap-3">
          <h3 className="text-sm font-semibold">{t("Settings.logs.title")}</h3>
          <Tooltip content={t("Settings.logs.refresh")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-8"
              aria-label={t("Settings.logs.refresh")}
              disabled={loading}
              onClick={() => void refresh()}
            >
              <RefreshCw className={loading ? "animate-spin" : undefined} />
            </Button>
          </Tooltip>
        </div>

        <form
          className="grid grid-cols-[8rem_minmax(0,1fr)] gap-2 max-[560px]:grid-cols-1"
          onSubmit={(event) => {
            event.preventDefault();
            void refresh();
          }}
        >
          <Select
            value={levelFilter}
            onValueChange={(value) =>
              setLevelFilter(value as RuntimeLogLevel | "all")
            }
          >
            <SelectTrigger aria-label={t("Settings.logs.levelFilter")}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">
                {t("Settings.logs.allLevels")}
              </SelectItem>
              {FILTER_LEVELS.map((item) => (
                <SelectItem key={item} value={item}>
                  {t(`Settings.logs.level.${item}`)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Input
            value={target}
            onChange={(event) => setTarget(event.target.value)}
            placeholder={t("Settings.logs.targetPlaceholder")}
            aria-label={t("Settings.logs.target")}
            maxLength={128}
          />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t("Settings.logs.queryPlaceholder")}
            aria-label={t("Settings.logs.query")}
            maxLength={256}
            className="col-span-2 max-[560px]:col-span-1"
          />
        </form>

        {failed ? (
          <p
            role="alert"
            className="text-destructive flex items-center gap-2 text-xs"
          >
            <CircleAlert className="size-4 shrink-0" />
            {t("Settings.logs.error")}
          </p>
        ) : null}

        <div className="overflow-hidden rounded-md border">
          <ScrollArea className="h-72 w-full">
            <table className="w-full table-fixed text-left text-xs">
              <thead className="bg-muted text-muted-foreground sticky top-0">
                <tr>
                  <th className="w-36 px-3 py-2 font-medium">
                    {t("Settings.logs.time")}
                  </th>
                  <th className="w-20 px-2 py-2 font-medium">
                    {t("Settings.logs.level")}
                  </th>
                  <th className="w-32 px-2 py-2 font-medium">
                    {t("Settings.logs.target")}
                  </th>
                  <th className="px-3 py-2 font-medium">
                    {t("Settings.logs.message")}
                  </th>
                </tr>
              </thead>
              <tbody>
                {page.entries.map((entry, index) => (
                  <tr
                    key={`${entry.timestamp}-${index}`}
                    className="border-t align-top"
                  >
                    <td className="px-3 py-2 whitespace-nowrap tabular-nums">
                      <time dateTime={entry.timestamp}>
                        {displayTime(entry.timestamp)}
                      </time>
                    </td>
                    <td className="px-2 py-2">
                      <Badge
                        variant={
                          entry.level === "error" ? "destructive" : "outline"
                        }
                      >
                        {t(`Settings.logs.level.${entry.level}`)}
                      </Badge>
                    </td>
                    <td className="px-2 py-2 break-words">{entry.target}</td>
                    <td className="px-3 py-2 break-words">
                      {entry.message}
                      {entry.errorCode ? (
                        <span className="text-muted-foreground ml-2">
                          {entry.errorCode}
                        </span>
                      ) : null}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            {page.entries.length === 0 && !loading ? (
              <p className="text-muted-foreground flex h-48 items-center justify-center px-4 text-sm">
                {t("Settings.logs.empty")}
              </p>
            ) : null}
          </ScrollArea>
        </div>
        {page.truncated ? (
          <p className="text-muted-foreground text-xs">
            {t("Settings.logs.truncated")}
          </p>
        ) : null}
      </section>
    </SettingItemGroup>
  );
}
