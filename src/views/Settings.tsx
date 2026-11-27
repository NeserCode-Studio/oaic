import { ThemeContext } from "@/contexts/theme";
import type { SettingsTab } from "@/contexts/settings";
import { useLocalStorageState } from "ahooks";
import { useContext, useMemo, useState } from "react";
import { useI18n, useToast } from "@/composables";
import {
  SettingItemGroup,
  SettingOptionalItem,
  SettingSelectItem,
} from "@/components/SettingItems";
import NeteaseLoginSetting from "@/components/accounts/NeteaseLoginSetting";
import LogSettings from "@/components/diagnostics/LogSettings";
import DownloadDirectorySetting from "@/components/music/DownloadDirectorySetting";
import AudioEffectSetting from "@/components/playback/AudioEffectSetting";
import GlobalShortcutSetting from "@/components/system/GlobalShortcutSetting";
import { Tabs, TabsList, TabsTrigger, TabsContent } from "@/components/ui/tabs";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import {
  CheckCircle2,
  Check,
  ChevronRight,
  Clock,
  History,
  Search,
  ScrollText,
  Settings2,
  Monitor,
  Moon,
  Sun,
  Trash2,
} from "lucide-react";

import type { SettingSelectItemItem, ThemeMode, ThemePalette } from "@/shared";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { Tooltip } from "@/components/framework/Tooltip";
import { cn } from "@/lib/utils";

/** 设置项索引：供搜索与「最近修改」跳转使用 */
interface SettingIndexItem {
  id: string;
  group: string;
  labelKey: string;
  keywords: string[];
}

const SETTING_INDEX: SettingIndexItem[] = [
  {
    id: "theme-mode",
    group: "general",
    labelKey: "Settings.items.theme.mode.title",
    keywords: ["theme", "mode", "system", "主题", "外观", "深色"],
  },
  {
    id: "theme-palette",
    group: "general",
    labelKey: "Settings.items.theme.palette.title",
    keywords: ["palette", "color", "主题", "配色", "颜色"],
  },
  {
    id: "lang",
    group: "general",
    labelKey: "Settings.items.lang.title",
    keywords: ["lang", "language", "i18n", "语言"],
  },
  {
    id: "auto-complete",
    group: "general",
    labelKey: "Settings.items.auto-complete.title",
    keywords: ["auto", "complete", "自动补全", "补全"],
  },
  {
    id: "netease-login",
    group: "general",
    labelKey: "Settings.items.netease-login.title",
    keywords: ["netease", "music", "login", "网易云", "音乐", "登录"],
  },
  {
    id: "download-directory",
    group: "general",
    labelKey: "Settings.items.download-directory.title",
    keywords: ["download", "folder", "directory", "下载", "目录", "空间"],
  },
  {
    id: "download-speed",
    group: "general",
    labelKey: "Settings.items.download-speed.title",
    keywords: ["download", "speed", "limit", "下载", "限速", "速度"],
  },
  {
    id: "global-shortcuts",
    group: "general",
    labelKey: "Settings.items.global-shortcuts.title",
    keywords: ["global", "shortcut", "hotkey", "全局", "快捷键", "热键"],
  },
  {
    id: "audio-effects",
    group: "general",
    labelKey: "Settings.groups.audio-effects.title",
    keywords: [
      "audio",
      "equalizer",
      "replaygain",
      "gapless",
      "fade",
      "音频",
      "均衡",
      "无缝",
      "淡入淡出",
    ],
  },
  {
    id: "log-level",
    group: "diagnostics",
    labelKey: "Settings.items.log-level.title",
    keywords: ["log", "diagnostics", "日志", "诊断", "级别"],
  },
];

interface ChangedRecord {
  id: string;
  label: string;
  group: string;
  at: number;
}

const MAX_HISTORY = 8;

const THEME_MODES: {
  value: ThemeMode;
  labelKey: string;
  icon: typeof Monitor;
}[] = [
  {
    value: "system",
    labelKey: "Settings.items.theme.mode.system",
    icon: Monitor,
  },
  {
    value: "light",
    labelKey: "Settings.items.theme.mode.light",
    icon: Sun,
  },
  {
    value: "dark",
    labelKey: "Settings.items.theme.mode.dark",
    icon: Moon,
  },
];

const THEME_PALETTES: { value: ThemePalette; labelKey: string }[] = [
  { value: "neutral", labelKey: "Settings.items.theme.palette.neutral" },
  { value: "ember", labelKey: "Settings.items.theme.palette.ember" },
  { value: "jade", labelKey: "Settings.items.theme.palette.jade" },
  { value: "aurora", labelKey: "Settings.items.theme.palette.aurora" },
];

export default function Settings({
  initialTab = "search",
}: {
  initialTab?: SettingsTab;
}) {
  const { t, setLang, lang } = useI18n();
  const { mode, palette, setThemeMode, setPalette } = useContext(ThemeContext);
  const [autoComplete, setAutoComplete] = useLocalStorageState(
    "use-auto-complete",
    {
      defaultValue: true,
    }
  );
  const { success, error } = useToast({
    duration: 2000,
  });

  /* 搜索历史 + 修改记录（localStorage 持久化） */
  const [searchHistory, setSearchHistory] = useLocalStorageState<string[]>(
    "settings-search-history",
    { defaultValue: [] }
  );
  const [changedRecords, setChangedRecords] = useLocalStorageState<
    ChangedRecord[]
  >("settings-changed-history", { defaultValue: [] });

  const history = searchHistory ?? [];
  const changed = changedRecords ?? [];

  /* 搜索状态 */
  const [query, setQuery] = useState("");
  const [activeTab, setActiveTab] = useState<string>(initialTab);

  const recordChange = (id: string, labelKey: string) => {
    const meta = SETTING_INDEX.find((item) => item.id === id);
    const record: ChangedRecord = {
      id,
      label: t(labelKey),
      group: meta?.group ?? "general",
      at: Date.now(),
    };
    setChangedRecords((prev) => {
      const list = prev ?? [];
      return [record, ...list.filter((r) => r.id !== id)].slice(0, MAX_HISTORY);
    });
  };

  const recordSearch = (term: string) => {
    const s = term.trim();
    if (!s) return;
    setSearchHistory((prev) => {
      const list = prev ?? [];
      return [s, ...list.filter((x) => x !== s)].slice(0, MAX_HISTORY);
    });
  };

  const clearHistory = () => {
    setSearchHistory([]);
    setChangedRecords([]);
  };

  const results = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return [];
    return SETTING_INDEX.filter((item) => {
      const label = t(item.labelKey).toLowerCase();
      return (
        label.includes(q) ||
        item.keywords.some((k) => k.toLowerCase().includes(q))
      );
    });
  }, [query, t]);

  const jumpTo = (group: string) => {
    setActiveTab(group);
    setQuery("");
  };

  /* setting lang item */
  const langItems: SettingSelectItemItem[] = [
    {
      value: "en-US",
      label: "English(US)",
    },
    {
      value: "zh-CN",
      label: "简体中文",
    },
  ];
  const langAction = (data: FormData) => {
    if (!data || !data.get("select") || data.get("select") === lang)
      return error("Settings.items.lang.error");

    setLang(data.get("select") as string);
    recordChange("lang", "Settings.items.lang.title");
    success("Settings.items.lang.success");
  };

  /* setting auto-complete item */
  const autoCompleteAction = (checked: boolean) => {
    setAutoComplete(checked);
    recordChange("auto-complete", "Settings.items.auto-complete.title");
    success("Settings.items.auto-complete.success");
  };

  return (
    <div className="view-settings">
      <Tabs value={activeTab} onValueChange={setActiveTab} className="w-full">
        <TabsList className="bg-muted/50 w-full justify-start gap-1 rounded-xl p-1">
          <TabsTrigger value="search" className="flex-none gap-1.5 rounded-lg">
            <Search className="icon-md" />
            {t("Settings.tabs.search")}
          </TabsTrigger>
          <TabsTrigger value="general" className="flex-none gap-1.5 rounded-lg">
            <Settings2 className="icon-md" />
            {t("Settings.tabs.general")}
          </TabsTrigger>
          <TabsTrigger
            value="diagnostics"
            className="flex-none gap-1.5 rounded-lg"
          >
            <ScrollText className="icon-md" />
            {t("Settings.tabs.diagnostics")}
          </TabsTrigger>
        </TabsList>

        <TabsContent value="search" className="mt-5">
          <div className="stack-5">
            <p className="text-muted-sm">{t("Settings.search.description")}</p>
            <div className="relative">
              <Search className="icon-md text-muted-foreground pointer-events-none absolute top-1/2 left-3 -translate-y-1/2" />
              <Input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") recordSearch(query);
                }}
                aria-label={t("Settings.tabs.search")}
                placeholder={t("Settings.search.placeholder")}
                className="bg-muted/40 h-10 rounded-lg pl-9"
              />
            </div>

            {query.trim() ? (
              <div className="stack-1">
                {results.length ? (
                  results.map((r) => (
                    <button
                      key={r.id}
                      type="button"
                      onClick={() => {
                        recordSearch(query);
                        jumpTo(r.group);
                      }}
                      title={t(r.labelKey)}
                      className="group hover:border-border hover:bg-accent/50 hover:text-accent-foreground focus-visible:ring-ring flex min-w-0 items-center gap-2 rounded-lg border border-transparent px-3 py-2 text-left text-sm transition-colors focus-visible:ring-2 focus-visible:outline-none"
                    >
                      <Search className="icon-action" />
                      <span className="min-w-0 flex-1 truncate">
                        {t(r.labelKey)}
                      </span>
                      <ChevronRight className="icon-sm text-muted-foreground/50 ml-auto shrink-0 transition-transform group-hover:translate-x-0.5" />
                    </button>
                  ))
                ) : (
                  <div className="border-border text-muted-sm rounded-lg border border-dashed px-3 py-6 text-center">
                    {t("Settings.search.empty")}
                  </div>
                )}
              </div>
            ) : (
              <div className="stack-5">
                {history.length || changed.length ? (
                  <>
                    {history.length ? (
                      <div className="stack-2">
                        <div className="row-label">
                          <Clock className="icon-sm" />
                          {t("Settings.search.history")}
                        </div>
                        <div className="flex flex-wrap gap-1.5">
                          {history.map((s) => (
                            <button
                              key={s}
                              type="button"
                              onClick={() => setQuery(s)}
                              title={s}
                              className="border-border/60 bg-muted/60 hover:border-primary/40 hover:bg-accent hover:text-accent-foreground focus-visible:ring-ring max-w-full truncate rounded-full border px-2.5 py-1 text-xs transition-colors focus-visible:ring-2 focus-visible:outline-none"
                            >
                              {s}
                            </button>
                          ))}
                        </div>
                      </div>
                    ) : null}

                    {changed.length ? (
                      <div className="stack-2">
                        <div className="row-label">
                          <History className="icon-sm" />
                          {t("Settings.search.changed")}
                        </div>
                        <div className="stack-1">
                          {changed.map((r) => (
                            <button
                              key={r.id}
                              type="button"
                              onClick={() => jumpTo(r.group)}
                              title={r.label}
                              className="group hover:bg-accent/50 hover:text-accent-foreground focus-visible:ring-ring flex min-w-0 items-center gap-2 rounded-lg px-3 py-2 text-left text-sm transition-colors focus-visible:ring-2 focus-visible:outline-none"
                            >
                              <CheckCircle2 className="icon-action" />
                              <span className="min-w-0 flex-1 truncate">
                                {r.label}
                              </span>
                            </button>
                          ))}
                        </div>
                      </div>
                    ) : null}

                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={clearHistory}
                      className="text-muted-foreground self-start"
                    >
                      <Trash2 className="icon-md" />
                      {t("Settings.search.clear")}
                    </Button>
                  </>
                ) : (
                  <div className="border-border flex flex-col items-center gap-2 rounded-lg border border-dashed px-3 py-10 text-center">
                    <Search className="text-muted-foreground/60 h-5 w-5" />
                    <p className="text-muted-sm">
                      {t("Settings.search.noHistory")}
                    </p>
                  </div>
                )}
              </div>
            )}
          </div>
        </TabsContent>

        <TabsContent value="general" className="mt-5">
          <div className="flex flex-col gap-4">
            <p className="text-muted-sm">{t("Settings.general.description")}</p>
            <SettingItemGroup title={t("Settings.groups.appearance.title")}>
              <div className="flex items-center justify-between gap-4 max-[560px]:flex-col max-[560px]:items-start">
                <div className="stack-1">
                  <p className="text-sm font-medium">
                    {t("Settings.items.theme.mode.title")}
                  </p>
                  <p className="text-muted-xs">
                    {t("Settings.items.theme.mode.description")}
                  </p>
                </div>
                <ToggleGroup
                  type="single"
                  variant="outline"
                  size="sm"
                  value={mode}
                  onValueChange={(value) => {
                    if (!value) return;
                    setThemeMode(value as ThemeMode);
                    recordChange(
                      "theme-mode",
                      "Settings.items.theme.mode.title"
                    );
                  }}
                  aria-label={t("Settings.items.theme.mode.title")}
                >
                  {THEME_MODES.map((item) => (
                    <ToggleGroupItem
                      key={item.value}
                      value={item.value}
                      aria-label={t(item.labelKey)}
                    >
                      <item.icon className="size-4" />
                      <span>{t(item.labelKey)}</span>
                    </ToggleGroupItem>
                  ))}
                </ToggleGroup>
              </div>
              <div className="flex items-center justify-between gap-4">
                <div className="stack-1">
                  <p className="text-sm font-medium">
                    {t("Settings.items.theme.palette.title")}
                  </p>
                  <p className="text-muted-xs">
                    {t("Settings.items.theme.palette.description")}
                  </p>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  {THEME_PALETTES.map((item) => {
                    const selected = palette === item.value;
                    return (
                      <Tooltip key={item.value} content={t(item.labelKey)}>
                        <button
                          type="button"
                          aria-label={t(item.labelKey)}
                          aria-pressed={selected}
                          onClick={() => {
                            setPalette(item.value);
                            recordChange(
                              "theme-palette",
                              "Settings.items.theme.palette.title"
                            );
                          }}
                          className={cn(
                            "bg-background focus-visible:ring-ring flex size-8 items-center justify-center rounded-md border-2 border-transparent text-white transition-colors outline-none focus-visible:ring-2 focus-visible:ring-offset-2",
                            selected && "border-ring"
                          )}
                        >
                          <span
                            className={cn(
                              "flex size-5 items-center justify-center rounded-sm",
                              `theme-swatch-${item.value}`
                            )}
                          >
                            {selected && <Check className="size-3.5" />}
                          </span>
                        </button>
                      </Tooltip>
                    );
                  })}
                </div>
              </div>
            </SettingItemGroup>
            <SettingSelectItem
              items={langItems}
              value={langItems.find((i) => i.value === lang)}
              label={t("Settings.items.lang.label")}
              placeholder={t("Settings.items.select.default.placeholder")}
              onItemSubmit={langAction}
              title={t("Settings.items.lang.title")}
              description={t("Settings.items.lang.description")}
            />
            <SettingOptionalItem
              label={t("Settings.items.auto-complete.label")}
              value={autoComplete}
              id="optional.auto-complete"
              onItemChange={autoCompleteAction}
              title={t("Settings.items.auto-complete.title")}
              description={t("Settings.items.auto-complete.description")}
            />
            <DownloadDirectorySetting
              onChanged={() =>
                recordChange(
                  "download-directory",
                  "Settings.items.download-directory.title"
                )
              }
              onSpeedLimitChanged={() =>
                recordChange(
                  "download-speed",
                  "Settings.items.download-speed.title"
                )
              }
            />
            <GlobalShortcutSetting
              onChanged={() =>
                recordChange(
                  "global-shortcuts",
                  "Settings.items.global-shortcuts.title"
                )
              }
            />
            <AudioEffectSetting
              onChanged={() =>
                recordChange(
                  "audio-effects",
                  "Settings.groups.audio-effects.title"
                )
              }
            />
            <SettingItemGroup title={t("Settings.groups.accounts.title")}>
              <NeteaseLoginSetting />
            </SettingItemGroup>
          </div>
        </TabsContent>

        <TabsContent value="diagnostics" className="mt-5">
          <LogSettings
            onLogLevelChange={() =>
              recordChange("log-level", "Settings.items.log-level.title")
            }
          />
        </TabsContent>
      </Tabs>
    </div>
  );
}
