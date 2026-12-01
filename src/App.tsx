import "./App.css";

import Titlebar from "@/components/framework/Titlebar";
import CommandDialog from "@/components/framework/CommandDialog";
import { Toaster } from "@/components/ui/sonner";
import {
  Routes,
  Route,
  Navigate,
  useLocation,
  useNavigate,
} from "react-router";

import { useTheme, useI18nLogic } from "@/composables";
import {
  lazy,
  Suspense,
  useEffect,
  useMemo,
  useState,
  useCallback,
  useRef,
} from "react";
import { getCurrentWindow, PhysicalPosition } from "@tauri-apps/api/window";
import { emitTo, listen } from "@tauri-apps/api/event";
import { WindowUtils } from "@/lib/window.utils";

import { THEME_EVENT, type ThemeEvent } from "@/shared/framework";
import { ThemeContext } from "@/contexts/theme";
import { NavigatorContext } from "@/contexts/navigator";
import { I18nContext } from "@/contexts/i18n";
import { lifecycle } from "@/lifecycle";
import SettingsDialog from "@/components/framework/SettingsDialog";
import AboutDialog from "@/components/framework/AboutDialog";
import MusicShell from "@/components/music/MusicShell";
import { SettingsDialogContext, type SettingsTab } from "@/contexts/settings";
import { createLogger } from "@/lib/logger";

const log = createLogger("App");

const MusicHome = lazy(() => import("@/views/music/Home"));
const NowPlaying = lazy(() => import("@/views/music/NowPlaying"));
const MusicLibrary = lazy(() => import("@/views/music/Library"));
const MusicPlaylists = lazy(() => import("@/views/music/Playlists"));
const MusicLocalPlaylistDetail = lazy(
  () => import("@/views/music/LocalPlaylistDetail")
);
const MusicQueue = lazy(() => import("@/views/music/Queue"));
const MusicDownloads = lazy(() => import("@/views/music/Downloads"));
const MusicDetail = lazy(() => import("@/views/music/Detail"));
const MusicRadioDetail = lazy(() => import("@/views/music/RadioDetail"));
const Software = lazy(() => import("@/views/Software"));
const Framework = lazy(() => import("@/views/Framework"));
const TrayMenu = lazy(() => import("@/views/TrayMenu"));

/**
 * 应用就绪钩子：主窗口显示并聚焦。
 *
 * 注册在模块作用域而非 useEffect —— effect 的清理函数会在 fire 完成前
 * 被 React 调用（async 函数体在第一个 await 前是同步的），导致钩子被提前
 * 卸载、从未执行。托盘窗口跳过逻辑放在 run 内部。
 */
const $windowMain = new WindowUtils("main");
lifecycle.register({
  id: "window.render-focus",
  stage: "ready",
  once: true,
  run: () => {
    if (getCurrentWindow().label === "tray") return;
    return $windowMain.renderFocus();
  },
});

function App() {
  /* I18n */
  const { lang, t, setLanguage } = useI18nLogic();
  /* Navigator */
  const navigate = useNavigate();
  const location = useLocation();
  const backgroundLocation =
    (
      location.state as {
        backgroundLocation?: typeof location;
      } | null
    )?.backgroundLocation ?? null;
  /* Theme */
  const { theme, mode, palette, setThemeMode, setPalette } = useTheme({
    localStorageKey: "theme-mode",
  });
  /* Detect current window */
  const currentLabel = getCurrentWindow().label;

  /* 弹窗状态 */
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsInitialTab, setSettingsInitialTab] =
    useState<SettingsTab>("search");
  const openSettings = useCallback((initialTab: SettingsTab = "search") => {
    setSettingsInitialTab(initialTab);
    setSettingsOpen(true);
  }, []);
  const [aboutOpen, setAboutOpen] = useState(false);
  const openAbout = useCallback(() => setAboutOpen(true), []);

  /* 生命周期阶段只触发一次（StrictMode 下 effect 会 double-invoke）
     注册在模块作用域，此处只负责按序触发。 */
  const firedRef = useRef(false);

  /* 挂载完成后依次触发 mount → ready
     两者放在同一个 effect 内按序 fire，保证阶段顺序；
     ready 触发的窗口聚焦等动作此时 React 已挂载完成。 */
  useEffect(() => {
    if (firedRef.current) return;
    firedRef.current = true;

    void lifecycle.fire("mount").then(() => lifecycle.fire("ready"));
  }, []);

  useEffect(() => {
    const nativeContextMenuSelector = [
      "input",
      "textarea",
      "select",
      '[contenteditable="true"]',
      "[data-native-context-menu]",
    ].join(",");

    const preventDragStart = (event: DragEvent) => {
      const target = event.target;
      if (
        target instanceof Element &&
        target.closest('[data-allow-drag="true"]')
      ) {
        return;
      }
      event.preventDefault();
    };
    const suppressBrowserContextMenu = (event: MouseEvent) => {
      const target = event.target;
      if (
        target instanceof Element &&
        target.closest(nativeContextMenuSelector)
      ) {
        return;
      }
      event.preventDefault();
    };

    document.addEventListener("dragstart", preventDragStart);
    document.addEventListener("contextmenu", suppressBrowserContextMenu);
    return () => {
      document.removeEventListener("dragstart", preventDragStart);
      document.removeEventListener("contextmenu", suppressBrowserContextMenu);
    };
  }, []);

  useEffect(() => {
    if (currentLabel === "tray") return;

    const unlistenPopup = listen<{ x: number; y: number }>(
      "tray-popup",
      async (event) => {
        const trayWindow = await WindowUtils.getWindowByLabel("tray");
        if (!trayWindow) {
          log.warn("tray-popup: tray window not found");
          return;
        }
        const size = await trayWindow.outerSize();
        const x = Math.round(event.payload.x - size.width / 2);
        const y = Math.max(0, Math.round(event.payload.y - size.height));
        await trayWindow.setPosition(new PhysicalPosition(x, y));
        await trayWindow.show();
        await trayWindow.setFocus();
        await emitTo("tray", THEME_EVENT, { mode, palette });
        log.info("tray menu popped", { x, y });
      }
    );

    const unlistenNavigate = listen<string>("navigate", (event) => {
      const target = event.payload;
      log.info("navigate event", target);
      if (target === "/settings") {
        openSettings();
      } else if (target === "/about") {
        openAbout();
      } else {
        navigate(target);
      }
    });

    return () => {
      void unlistenPopup.then((fn) => fn());
      void unlistenNavigate.then((fn) => fn());
    };
  }, [navigate, currentLabel, openSettings, openAbout, mode, palette]);

  /* 固定 Context value 引用，避免任意状态变化导致所有消费者全量重渲染 */
  const i18nValue = useMemo(
    () => ({ lang, t, setLang: setLanguage }),
    [lang, t, setLanguage]
  );
  const themeValue = useMemo(
    () => ({ theme, mode, palette, setThemeMode, setPalette }),
    [theme, mode, palette, setThemeMode, setPalette]
  );
  useEffect(() => {
    if (currentLabel === "tray") {
      const unlistenTheme = listen<ThemeEvent>(THEME_EVENT, ({ payload }) => {
        setThemeMode(payload.mode);
        setPalette(payload.palette);
      });
      return () => {
        void unlistenTheme.then((fn) => fn());
      };
    }

    void emitTo("tray", THEME_EVENT, { mode, palette });
    return undefined;
  }, [currentLabel, mode, palette, setThemeMode, setPalette]);

  const navigatorValue = useMemo(() => ({ navigator: navigate }), [navigate]);
  const settingsValue = useMemo(
    () => ({ openSettings, openAbout }),
    [openSettings, openAbout]
  );

  if (currentLabel === "tray") {
    return (
      <I18nContext.Provider value={i18nValue}>
        <ThemeContext.Provider value={themeValue}>
          <Suspense fallback={null}>
            <TrayMenu />
          </Suspense>
        </ThemeContext.Provider>
      </I18nContext.Provider>
    );
  }

  return (
    <>
      <SettingsDialogContext.Provider value={settingsValue}>
        <I18nContext.Provider value={i18nValue}>
          <ThemeContext.Provider value={themeValue}>
            <NavigatorContext.Provider value={navigatorValue}>
              <main id="app-main" className="app-shell">
                <Titlebar />
                <CommandDialog />

                <MusicShell>
                  <Suspense fallback={null}>
                    <Routes location={backgroundLocation ?? location}>
                      <Route path="/" index element={<MusicHome />} />
                      <Route
                        path="/search"
                        element={<Navigate to="/" replace />}
                      />
                      <Route path="/now-playing" element={<NowPlaying />} />
                      <Route
                        path="/track/:source/:nativeId"
                        element={<MusicDetail kind="track" />}
                      />
                      <Route
                        path="/artist/:source/:nativeId"
                        element={<MusicDetail kind="artist" />}
                      />
                      <Route
                        path="/album/:source/:nativeId"
                        element={<MusicDetail kind="album" />}
                      />
                      <Route
                        path="/playlist/:source/:nativeId"
                        element={<MusicDetail kind="playlist" />}
                      />
                      <Route
                        path="/radio/:source/:nativeId"
                        element={<MusicRadioDetail />}
                      />
                      <Route path="/library" element={<MusicLibrary />} />
                      <Route path="/playlists" element={<MusicPlaylists />} />
                      <Route
                        path="/local-playlist/:playlistId"
                        element={<MusicLocalPlaylistDetail />}
                      />
                      <Route path="/queue" element={<MusicQueue />} />
                      <Route path="/downloads" element={<MusicDownloads />} />
                      <Route path="/software" element={<Software />} />
                      <Route path="/framework" element={<Framework />} />
                      <Route path="*" element={<MusicHome />} />
                    </Routes>
                  </Suspense>
                </MusicShell>
                {backgroundLocation ? (
                  <Suspense fallback={null}>
                    <NowPlaying />
                  </Suspense>
                ) : null}
              </main>
              <SettingsDialog
                open={settingsOpen}
                initialTab={settingsInitialTab}
                onOpenChange={setSettingsOpen}
              />
              <AboutDialog open={aboutOpen} onOpenChange={setAboutOpen} />
              <Toaster richColors theme={theme} position="bottom-right" />
            </NavigatorContext.Provider>
          </ThemeContext.Provider>
        </I18nContext.Provider>
      </SettingsDialogContext.Provider>
    </>
  );
}

export { App };
