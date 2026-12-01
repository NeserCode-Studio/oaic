import { useContext, useEffect, useMemo, useState } from "react";
import { useLocalStorageState } from "ahooks";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  AudioLines,
  Check,
  CheckCircle2,
  ChevronRight,
  Clock,
  DatabaseBackup,
  Download,
  History,
  Monitor,
  MonitorCog,
  Moon,
  Palette,
  RotateCcw,
  Search,
  ScrollText,
  Settings2,
  Sun,
  Trash2,
  UserRound,
} from "lucide-react";

import NeteaseLoginSetting from "@/components/accounts/NeteaseLoginSetting";
import LogSettings from "@/components/diagnostics/LogSettings";
import { Tooltip } from "@/components/framework/Tooltip";
import { LyricStyleControls } from "@/components/music/LyricStyleSettings";
import DownloadDirectorySetting from "@/components/music/DownloadDirectorySetting";
import AudioEffectSetting from "@/components/playback/AudioEffectSetting";
import SettingsTransferSetting from "@/components/settings/SettingsTransferSetting";
import {
  SettingItemGroup,
  SettingItemShell,
  SettingOptionalItem,
  SettingSelectItem,
} from "@/components/SettingItems";
import GlobalShortcutSetting from "@/components/system/GlobalShortcutSetting";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { useI18n, useToast } from "@/composables";
import type { SettingsTab } from "@/contexts/settings";
import { ThemeContext } from "@/contexts/theme";
import {
  DEFAULT_LYRIC_STYLE_SETTINGS,
  type LyricStyleSettings,
} from "@/lib/lyric-style";
import { cn } from "@/lib/utils";
import type { SettingSelectItemItem, ThemeMode, ThemePalette } from "@/shared";

interface SettingIndexItem {
  id: string;
  group: Exclude<SettingsTab, "search">;
  labelKey: string;
  keywords: string[];
}

interface ChangedRecord {
  id: string;
  label: string;
  group: SettingsTab;
  at: number;
}

const SETTING_INDEX: SettingIndexItem[] = [
  {
    id: "theme-mode",
    group: "appearance",
    labelKey: "Settings.items.theme.mode.title",
    keywords: ["theme", "mode", "system", "主题", "外观", "深色"],
  },
  {
    id: "theme-palette",
    group: "appearance",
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
    id: "audio-effects",
    group: "playback",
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
    id: "lyrics-style",
    group: "playback",
    labelKey: "Settings.items.lyrics-style.title",
    keywords: ["lyrics", "font", "spacing", "歌词", "字号", "行距", "逐字"],
  },
  {
    id: "in-app-lyrics",
    group: "playback",
    labelKey: "Settings.items.in-app-lyrics.title",
    keywords: ["lyrics", "overlay", "歌词", "应用内歌词", "浮层"],
  },
  {
    id: "player-spectrum",
    group: "playback",
    labelKey: "Settings.items.player-spectrum.title",
    keywords: ["spectrum", "visualizer", "频谱", "可视化"],
  },
  {
    id: "download-directory",
    group: "downloads",
    labelKey: "Settings.items.download-directory.title",
    keywords: ["download", "folder", "directory", "下载", "目录", "空间"],
  },
  {
    id: "download-speed",
    group: "downloads",
    labelKey: "Settings.items.download-speed.title",
    keywords: ["download", "speed", "limit", "下载", "限速", "速度"],
  },
  {
    id: "always-on-top",
    group: "system",
    labelKey: "Settings.items.always-on-top.title",
    keywords: ["window", "pin", "top", "窗口", "置顶"],
  },
  {
    id: "global-shortcuts",
    group: "system",
    labelKey: "Settings.items.global-shortcuts.title",
    keywords: ["global", "shortcut", "hotkey", "全局", "快捷键", "热键"],
  },
  {
    id: "netease-login",
    group: "accounts",
    labelKey: "Settings.items.netease-login.title",
    keywords: ["netease", "music", "login", "网易云", "音乐", "登录", "账号"],
  },
  {
    id: "log-level",
    group: "diagnostics",
    labelKey: "Settings.items.log-level.title",
    keywords: ["log", "diagnostics", "日志", "诊断", "级别"],
  },
  {
    id: "settings-transfer",
    group: "data",
    labelKey: "Settings.items.settings-transfer.title",
    keywords: ["export", "import", "backup", "导出", "导入", "备份", "迁移"],
  },
];

const MAX_HISTORY = 8;

const SETTINGS_TABS: {
  value: SettingsTab;
  icon: typeof Search;
  labelKey: string;
}[] = [
  { value: "search", icon: Search, labelKey: "Settings.tabs.search" },
  { value: "general", icon: Settings2, labelKey: "Settings.tabs.general" },
  { value: "appearance", icon: Palette, labelKey: "Settings.tabs.appearance" },
  { value: "playback", icon: AudioLines, labelKey: "Settings.tabs.playback" },
  { value: "downloads", icon: Download, labelKey: "Settings.tabs.downloads" },
  { value: "system", icon: MonitorCog, labelKey: "Settings.tabs.system" },
  { value: "accounts", icon: UserRound, labelKey: "Settings.tabs.accounts" },
  {
    value: "diagnostics",
    icon: ScrollText,
    labelKey: "Settings.tabs.diagnostics",
  },
  { value: "data", icon: DatabaseBackup, labelKey: "Settings.tabs.data" },
];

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

const currentWindow = getCurrentWindow();

export default function Settings({
  initialTab = "search",
}: {
  initialTab?: SettingsTab;
}) {
  const { t, setLang, lang } = useI18n();
  const { mode, palette, setThemeMode, setPalette } = useContext(ThemeContext);
  const { success, error } = useToast({ duration: 2000 });
  const [activeTab, setActiveTab] = useState<SettingsTab>(initialTab);
  const [query, setQuery] = useState("");
  const [autoComplete, setAutoComplete] = useLocalStorageState(
    "use-auto-complete",
    {
      defaultValue: true,
      listenStorageChange: true,
    }
  );
  const [alwaysOnTop, setAlwaysOnTop] = useLocalStorageState<boolean>(
    "app-always-on-top",
    {
      defaultValue: false,
      listenStorageChange: true,
    }
  );
  const [lyricStyle, setLyricStyle] = useLocalStorageState<LyricStyleSettings>(
    "lyrics-style-v1",
    {
      defaultValue: DEFAULT_LYRIC_STYLE_SETTINGS,
      listenStorageChange: true,
    }
  );
  const [inAppLyricsVisible, setInAppLyricsVisible] =
    useLocalStorageState<boolean>("in-app-lyrics-visible-v1", {
      defaultValue: false,
      listenStorageChange: true,
    });
  const [playerSpectrumVisible, setPlayerSpectrumVisible] =
    useLocalStorageState<boolean>("player-spectrum-visible-v1", {
      defaultValue: true,
      listenStorageChange: true,
    });
  const [searchHistory, setSearchHistory] = useLocalStorageState<string[]>(
    "settings-search-history",
    { defaultValue: [] }
  );
  const [changedRecords, setChangedRecords] = useLocalStorageState<
    ChangedRecord[]
  >("settings-changed-history", { defaultValue: [] });

  const history = searchHistory ?? [];
  const changed = changedRecords ?? [];
  const normalizedLyricStyle = lyricStyle ?? DEFAULT_LYRIC_STYLE_SETTINGS;

  useEffect(() => {
    setActiveTab(initialTab);
  }, [initialTab]);

  const recordChange = (id: string, labelKey: string) => {
    const meta = SETTING_INDEX.find((item) => item.id === id);
    const record: ChangedRecord = {
      id,
      label: t(labelKey),
      group: meta?.group ?? "general",
      at: Date.now(),
    };
    setChangedRecords((previous) => {
      const list = previous ?? [];
      return [record, ...list.filter((item) => item.id !== id)].slice(
        0,
        MAX_HISTORY
      );
    });
  };

  const recordSearch = (term: string) => {
    const value = term.trim();
    if (!value) return;
    setSearchHistory((previous) => {
      const list = previous ?? [];
      return [value, ...list.filter((item) => item !== value)].slice(
        0,
        MAX_HISTORY
      );
    });
  };

  const clearHistory = () => {
    setSearchHistory([]);
    setChangedRecords([]);
  };

  const results = useMemo(() => {
    const value = query.trim().toLowerCase();
    if (!value) return [];
    return SETTING_INDEX.filter((item) => {
      const label = t(item.labelKey).toLowerCase();
      return (
        label.includes(value) ||
        item.keywords.some((keyword) => keyword.toLowerCase().includes(value))
      );
    });
  }, [query, t]);

  const jumpTo = (group: SettingsTab) => {
    setActiveTab(group);
    setQuery("");
  };

  const langItems: SettingSelectItemItem[] = [
    { value: "en-US", label: "English(US)" },
    { value: "zh-CN", label: "简体中文" },
  ];

  const langAction = (data: FormData) => {
    const next = data.get("select");
    if (!next || next === lang) {
      error("Settings.items.lang.error");
      return;
    }
    setLang(String(next));
    recordChange("lang", "Settings.items.lang.title");
    success("Settings.items.lang.success");
  };

  const autoCompleteAction = (checked: boolean) => {
    setAutoComplete(checked);
    recordChange("auto-complete", "Settings.items.auto-complete.title");
    success("Settings.items.auto-complete.success");
  };

  const changeAlwaysOnTop = (checked: boolean) => {
    setAlwaysOnTop(checked);
    void currentWindow.setAlwaysOnTop(checked);
    recordChange("always-on-top", "Settings.items.always-on-top.title");
  };

  const changeLyricStyle = (value: LyricStyleSettings) => {
    setLyricStyle(value);
    recordChange("lyrics-style", "Settings.items.lyrics-style.title");
  };

  return (
    <div className="view-settings flex min-h-0 flex-1">
      <Tabs
        orientation="vertical"
        value={activeTab}
        onValueChange={(value) => setActiveTab(value as SettingsTab)}
        className="flex min-h-0 flex-1 flex-col gap-0 md:grid md:grid-cols-[12rem_minmax(0,1fr)]"
      >
        <div className="bg-muted/25 shrink-0 border-b p-2 md:overflow-y-auto md:border-r md:border-b-0 md:p-3">
          <TabsList
            className="h-auto w-full flex-row justify-start gap-1 overflow-x-auto bg-transparent p-0 md:flex-col md:items-stretch md:overflow-visible"
            aria-label={t("Settings.navigation")}
          >
            {SETTINGS_TABS.map((item) => (
              <TabsTrigger
                key={item.value}
                value={item.value}
                className="h-9 flex-none justify-start rounded-lg px-2.5 md:w-full"
              >
                <item.icon className="size-4" />
                <span>{t(item.labelKey)}</span>
              </TabsTrigger>
            ))}
          </TabsList>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto w-full max-w-3xl px-4 py-5 md:px-6">
            <TabsContent value="search" className="mt-0">
              <div className="stack-5">
                <p className="text-muted-sm">
                  {t("Settings.search.description")}
                </p>
                <div className="relative">
                  <Search className="icon-md text-muted-foreground pointer-events-none absolute top-1/2 left-3 -translate-y-1/2" />
                  <Input
                    value={query}
                    onChange={(event) => setQuery(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") recordSearch(query);
                    }}
                    aria-label={t("Settings.tabs.search")}
                    placeholder={t("Settings.search.placeholder")}
                    className="bg-muted/40 h-10 rounded-lg pl-9"
                  />
                </div>

                {query.trim() ? (
                  <div className="stack-1">
                    {results.length ? (
                      results.map((item) => (
                        <button
                          key={item.id}
                          type="button"
                          onClick={() => {
                            recordSearch(query);
                            jumpTo(item.group);
                          }}
                          title={t(item.labelKey)}
                          className="group hover:border-border hover:bg-accent/50 hover:text-accent-foreground focus-visible:ring-ring flex min-w-0 items-center gap-3 rounded-lg border border-transparent px-3 py-2 text-left text-sm transition-colors focus-visible:ring-2 focus-visible:outline-none"
                        >
                          <Search className="icon-action shrink-0" />
                          <span className="min-w-0 flex-1 truncate">
                            {t(item.labelKey)}
                          </span>
                          <span className="text-muted-foreground shrink-0 text-xs">
                            {t(`Settings.tabs.${item.group}`)}
                          </span>
                          <ChevronRight className="icon-sm text-muted-foreground/50 shrink-0 transition-transform group-hover:translate-x-0.5" />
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
                              {history.map((value) => (
                                <button
                                  key={value}
                                  type="button"
                                  onClick={() => setQuery(value)}
                                  title={value}
                                  className="border-border/60 bg-muted/60 hover:border-primary/40 hover:bg-accent hover:text-accent-foreground focus-visible:ring-ring max-w-full truncate rounded-full border px-2.5 py-1 text-xs transition-colors focus-visible:ring-2 focus-visible:outline-none"
                                >
                                  {value}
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
                              {changed.map((record) => (
                                <button
                                  key={record.id}
                                  type="button"
                                  onClick={() => jumpTo(record.group)}
                                  title={record.label}
                                  className="group hover:bg-accent/50 hover:text-accent-foreground focus-visible:ring-ring flex min-w-0 items-center gap-2 rounded-lg px-3 py-2 text-left text-sm transition-colors focus-visible:ring-2 focus-visible:outline-none"
                                >
                                  <CheckCircle2 className="icon-action" />
                                  <span className="min-w-0 flex-1 truncate">
                                    {record.label}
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

            <TabsContent value="general" className="mt-0">
              <div className="flex flex-col gap-4">
                <p className="text-muted-sm">
                  {t("Settings.categories.general.description")}
                </p>
                <SettingSelectItem
                  items={langItems}
                  value={langItems.find((item) => item.value === lang)}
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
              </div>
            </TabsContent>

            <TabsContent value="appearance" className="mt-0">
              <div className="flex flex-col gap-4">
                <p className="text-muted-sm">
                  {t("Settings.categories.appearance.description")}
                </p>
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
                  <div className="flex items-center justify-between gap-4 max-[560px]:flex-col max-[560px]:items-start">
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
                                {selected ? (
                                  <Check className="size-3.5" />
                                ) : null}
                              </span>
                            </button>
                          </Tooltip>
                        );
                      })}
                    </div>
                  </div>
                </SettingItemGroup>
              </div>
            </TabsContent>

            <TabsContent value="playback" className="mt-0">
              <div className="flex flex-col gap-5">
                <p className="text-muted-sm">
                  {t("Settings.categories.playback.description")}
                </p>
                <AudioEffectSetting
                  onChanged={() =>
                    recordChange(
                      "audio-effects",
                      "Settings.groups.audio-effects.title"
                    )
                  }
                />
                <SettingItemGroup
                  title={t("Settings.groups.lyrics.title")}
                  description={t("Settings.groups.lyrics.description")}
                >
                  <div className="border-border/60 bg-card rounded-xl border p-4">
                    <div className="flex items-center justify-between gap-4">
                      <div className="stack-1 min-w-0">
                        <p className="text-sm font-medium">
                          {t("Settings.items.lyrics-style.title")}
                        </p>
                        <p className="text-muted-xs">
                          {t("Settings.items.lyrics-style.description")}
                        </p>
                      </div>
                      <Tooltip content={t("Music.lyrics.resetStyle")}>
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon"
                          className="size-8"
                          aria-label={t("Music.lyrics.resetStyle")}
                          onClick={() =>
                            changeLyricStyle(DEFAULT_LYRIC_STYLE_SETTINGS)
                          }
                        >
                          <RotateCcw />
                        </Button>
                      </Tooltip>
                    </div>
                    <LyricStyleControls
                      className="mt-4"
                      value={normalizedLyricStyle}
                      onChange={changeLyricStyle}
                    />
                  </div>
                </SettingItemGroup>
                <SettingItemGroup
                  title={t("Settings.groups.player-display.title")}
                  description={t("Settings.groups.player-display.description")}
                >
                  <SettingItemShell
                    title={t("Settings.items.in-app-lyrics.title")}
                    description={t("Settings.items.in-app-lyrics.description")}
                  >
                    <Switch
                      checked={inAppLyricsVisible === true}
                      aria-label={t("Settings.items.in-app-lyrics.title")}
                      onCheckedChange={(checked) => {
                        setInAppLyricsVisible(checked);
                        recordChange(
                          "in-app-lyrics",
                          "Settings.items.in-app-lyrics.title"
                        );
                      }}
                    />
                  </SettingItemShell>
                  <SettingItemShell
                    title={t("Settings.items.player-spectrum.title")}
                    description={t(
                      "Settings.items.player-spectrum.description"
                    )}
                  >
                    <Switch
                      checked={playerSpectrumVisible !== false}
                      aria-label={t("Settings.items.player-spectrum.title")}
                      onCheckedChange={(checked) => {
                        setPlayerSpectrumVisible(checked);
                        recordChange(
                          "player-spectrum",
                          "Settings.items.player-spectrum.title"
                        );
                      }}
                    />
                  </SettingItemShell>
                </SettingItemGroup>
              </div>
            </TabsContent>

            <TabsContent value="downloads" className="mt-0">
              <div className="flex flex-col gap-4">
                <p className="text-muted-sm">
                  {t("Settings.categories.downloads.description")}
                </p>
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
              </div>
            </TabsContent>

            <TabsContent value="system" className="mt-0">
              <div className="flex flex-col gap-5">
                <p className="text-muted-sm">
                  {t("Settings.categories.system.description")}
                </p>
                <SettingItemGroup
                  title={t("Settings.groups.window.title")}
                  description={t("Settings.groups.window.description")}
                >
                  <SettingItemShell
                    title={t("Settings.items.always-on-top.title")}
                    description={t("Settings.items.always-on-top.description")}
                  >
                    <Switch
                      checked={alwaysOnTop === true}
                      aria-label={t("Settings.items.always-on-top.title")}
                      onCheckedChange={changeAlwaysOnTop}
                    />
                  </SettingItemShell>
                </SettingItemGroup>
                <GlobalShortcutSetting
                  onChanged={() =>
                    recordChange(
                      "global-shortcuts",
                      "Settings.items.global-shortcuts.title"
                    )
                  }
                />
              </div>
            </TabsContent>

            <TabsContent value="accounts" className="mt-0">
              <div className="flex flex-col gap-4">
                <p className="text-muted-sm">
                  {t("Settings.categories.accounts.description")}
                </p>
                <SettingItemGroup title={t("Settings.groups.accounts.title")}>
                  <NeteaseLoginSetting />
                </SettingItemGroup>
              </div>
            </TabsContent>

            <TabsContent value="diagnostics" className="mt-0">
              <div className="flex flex-col gap-4">
                <p className="text-muted-sm">
                  {t("Settings.categories.diagnostics.description")}
                </p>
                <LogSettings
                  onLogLevelChange={() =>
                    recordChange("log-level", "Settings.items.log-level.title")
                  }
                />
              </div>
            </TabsContent>

            <TabsContent value="data" className="mt-0">
              <div className="flex flex-col gap-4">
                <p className="text-muted-sm">
                  {t("Settings.categories.data.description")}
                </p>
                <SettingsTransferSetting />
              </div>
            </TabsContent>
          </div>
        </div>
      </Tabs>
    </div>
  );
}
