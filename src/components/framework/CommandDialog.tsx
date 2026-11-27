import * as React from "react";
import {
  Home,
  Settings,
  RefreshCcw,
  Sparkles,
  Pause,
  Play,
  SkipBack,
  SkipForward,
} from "lucide-react";
import { useMemoizedFn } from "ahooks";

import {
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandShortcut,
} from "@/components/ui/command";

import { NavigatorContext } from "@/contexts/navigator";
import { useI18n, useSuperCommand } from "@/composables";
import { I18nContext } from "@/contexts/i18n";
import { ThemeContext } from "@/contexts/theme";
import { useSettingsDialog } from "@/contexts/settings";
import {
  playNextTrack,
  playPreviousTrack,
  togglePlayback,
  usePlayback,
} from "@/lib/playback-store";

const SUPER_PREFIX = "@super";
const SUPER_CMD = "super";

interface CommonItem {
  value: string;
  icon: React.ElementType;
  label: string;
  shortcut?: string;
  keywords: string[];
  disabled?: boolean;
}

export default function CommandMenu() {
  const { t } = useI18n();
  const playback = usePlayback();
  const [open, setOpen] = React.useState(false);
  const { navigator } = React.useContext(NavigatorContext);
  const { openSettings } = useSettingsDialog();
  const i18nCtx = React.useContext(I18nContext);
  const setLang = i18nCtx?.setLang ?? (() => {});
  const { setThemeMode } = React.useContext(ThemeContext) ?? {};
  const setTheme = setThemeMode ?? (() => {});

  // cmdk 搜索值
  const [cmdkSearch, setCmdkSearch] = React.useState("");

  const superCmd = useSuperCommand({
    navigate: navigator,
    setLang,
    setTheme,
    openSettings,
  });

  // ── Super 模式判定 ────────────────────────────────────────
  const isSuperMode = cmdkSearch.startsWith(SUPER_PREFIX + " ");
  const superQuery = isSuperMode
    ? cmdkSearch
        .slice(SUPER_PREFIX.length + 1)
        .trim()
        .toLowerCase()
    : "";
  const superResults = isSuperMode
    ? superQuery
      ? superCmd.commands.filter(
          (cmd) =>
            cmd.id.toLowerCase().includes(superQuery) ||
            cmd.keywords.some((k) => k.toLowerCase().includes(superQuery))
        )
      : superCmd.commands
    : [];

  // ── 普通命令 ──────────────────────────────────────────────
  const commonItems: CommonItem[] = [
    {
      value: "playback::toggle",
      icon: ["playing", "resolving", "buffering"].includes(
        playback.playback.state
      )
        ? Pause
        : Play,
      label: ["playing", "resolving", "buffering"].includes(
        playback.playback.state
      )
        ? t("Music.player.pause")
        : t("Music.player.play"),
      keywords: ["play", "pause", "播放", "暂停"],
      disabled: playback.queue.items.length === 0,
    },
    {
      value: "playback::previous",
      icon: SkipBack,
      label: t("Music.player.previous"),
      keywords: ["previous", "上一首"],
      disabled: playback.queue.items.length === 0,
    },
    {
      value: "playback::next",
      icon: SkipForward,
      label: t("Music.player.next"),
      keywords: ["next", "下一首"],
      disabled: playback.queue.items.length === 0,
    },
    {
      value: "navigate::/",
      icon: Home,
      label: t("Command.turnto.home"),
      shortcut: "Ctrl+H",
      keywords: ["home", "index", "首页", "主页"],
    },
    {
      value: "settings::open",
      icon: Settings,
      label: t("Command.turnto.settings"),
      shortcut: "Ctrl+,",
      keywords: ["settings", "设置", "配置", "选项", "preferences"],
    },
    {
      value: "reload",
      icon: RefreshCcw,
      label: t("Command.suggestions.reload"),
      keywords: ["reload", "refresh", "重新加载", "刷新"],
    },
  ];

  // ── 命令选择 ──────────────────────────────────────────────
  function handleSelect(command: string) {
    if (isSuperMode) {
      // Super 模式：根据 superQuery 匹配执行，不依赖 command 参数
      if (superResults.length === 1) {
        superCmd.execute(superResults[0].id);
      }
      // 0 或多条匹配：不执行（秘密命令，无提示）
      setOpen(false);
      setCmdkSearch("");
      return;
    }

    const [symbol, value] = command.split("::");

    if (symbol === "navigate") {
      navigator(value);
    } else if (symbol === "playback") {
      if (value === "toggle") void togglePlayback(playback);
      if (value === "previous") void playPreviousTrack();
      if (value === "next") void playNextTrack();
    } else if (symbol === "settings") {
      openSettings();
    } else if (symbol === "reload") {
      navigator("/");
      window.location.reload();
    } else if (symbol === SUPER_CMD) {
      const item = superCmd.commands.find((c) => c.id === value);
      if (!item) return;
      superCmd.execute(item.id);
    }

    setOpen(false);
    setCmdkSearch("");
  }

  const handleInputChange = useMemoizedFn((val: string) => setCmdkSearch(val));

  const openShortcut = useMemoizedFn((e: KeyboardEvent) => {
    const modifier = e.metaKey || e.ctrlKey;
    if (modifier && e.key.toLowerCase() === "k") {
      e.preventDefault();
      setOpen((prev) => !prev);
      setCmdkSearch("");
      return;
    }
    if (modifier && e.key === ",") {
      e.preventDefault();
      openSettings();
      return;
    }
    if (modifier && e.key.toLowerCase() === "h") {
      e.preventDefault();
      navigator("/");
    }
  });

  React.useEffect(() => {
    document.addEventListener("keydown", openShortcut);
    return () => document.removeEventListener("keydown", openShortcut);
  }, [openShortcut]);

  /* 标题栏「编辑 > 查找」通过自定义事件打开命令面板 */
  React.useEffect(() => {
    const handler = () => {
      setOpen(true);
      setCmdkSearch("");
    };
    window.addEventListener("app:open-command-palette", handler);
    return () =>
      window.removeEventListener("app:open-command-palette", handler);
  }, []);

  return (
    <CommandDialog open={open} onOpenChange={setOpen}>
      <CommandInput
        value={cmdkSearch}
        onValueChange={handleInputChange}
        placeholder={t("Command.placeholder")}
      />
      <CommandList>
        {isSuperMode ? (
          // ── Super 模式：只显示一条占位符，不暴露具体命令 ──
          <>
            <CommandEmpty>{t("Command.super.empty")}</CommandEmpty>
            <CommandGroup heading={t("Command.super.heading")}>
              <CommandItem
                // value 设为 cmdkSearch，确保 cmdk 默认 filter 永远匹配
                value={cmdkSearch}
                onSelect={handleSelect}
              >
                <Sparkles className="icon-md mr-2" />
                <span>{SUPER_PREFIX}</span>
              </CommandItem>
            </CommandGroup>
          </>
        ) : (
          // ── 普通模式：正常展示 ──────────────────────────────
          <>
            <CommandEmpty>{t("Command.notFound")}</CommandEmpty>
            <CommandGroup heading={t("Command.suggestions")}>
              {commonItems.map((item) => (
                <CommandItem
                  key={item.value}
                  value={item.value}
                  onSelect={handleSelect}
                  keywords={item.keywords}
                  disabled={item.disabled}
                >
                  <item.icon className="icon-md mr-2" />
                  <span className="flex-1">{item.label}</span>
                  {item.shortcut && (
                    <CommandShortcut>{item.shortcut}</CommandShortcut>
                  )}
                </CommandItem>
              ))}
            </CommandGroup>
          </>
        )}
      </CommandList>
    </CommandDialog>
  );
}
