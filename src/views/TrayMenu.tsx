import { useEffect, useCallback, useRef } from "react";
import { getCurrentWindow, PhysicalSize } from "@tauri-apps/api/window";

import { useI18n } from "@/composables";
import { WindowUtils } from "@/lib/window.utils";

import { Info, Settings, LogOut } from "lucide-react";

type MenuAction = "about" | "settings" | "quit";

const menuItems: { action: MenuAction; icon: typeof Info; labelKey: string }[] =
  [
    { action: "about", icon: Info, labelKey: "Tray.menu.about" },
    { action: "settings", icon: Settings, labelKey: "Tray.menu.settings" },
    { action: "quit", icon: LogOut, labelKey: "Tray.menu.quit" },
  ];

export default function TrayMenu() {
  const { t } = useI18n();
  const trayWin = useRef(getCurrentWindow());
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const win = trayWin.current;
    win.hide();

    if (menuRef.current) {
      const h = menuRef.current.scrollHeight;
      if (h > 0) win.setSize(new PhysicalSize(220, h));
    }

    const onBlur = () => {
      win.hide();
    };
    window.addEventListener("blur", onBlur);

    const unlisten = win.onFocusChanged((focused) => {
      if (!focused) onBlur();
    });
    return () => {
      window.removeEventListener("blur", onBlur);
      unlisten.then((fn) => fn?.());
    };
  }, []);

  const handleAction = useCallback(async (action: MenuAction) => {
    const win = trayWin.current;
    switch (action) {
      case "about": {
        const mainWin = await WindowUtils.getWindowByLabel("main");
        if (mainWin) await mainWin.emit("navigate", "/about");
        await WindowUtils.showAndFocus("main");
        break;
      }
      case "settings": {
        const mainWin = await WindowUtils.getWindowByLabel("main");
        if (mainWin) await mainWin.emit("navigate", "/settings");
        await WindowUtils.showAndFocus("main");
        break;
      }
      case "quit": {
        await WindowUtils.windowsQuit();
        break;
      }
    }
    await win.hide();
  }, []);

  return (
    <div
      ref={menuRef}
      className="bg-popover text-popover-foreground w-full select-none"
    >
      <div className="py-1">
        {menuItems.map((item, index) => {
          const Icon = item.icon;
          const isLast = index === menuItems.length - 1;
          return (
            <div key={item.action}>
              <button
                onClick={() => handleAction(item.action)}
                className="hover:bg-accent hover:text-accent-foreground focus-visible:ring-ring flex w-full items-center gap-3 px-3 py-2 text-sm transition-colors focus-visible:ring-2 focus-visible:outline-none"
              >
                <Icon className="h-4 w-4 shrink-0" />
                <span>{t(item.labelKey)}</span>
              </button>
              {index === 0 && !isLast && (
                <div className="bg-border mx-3 my-1 h-px" />
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
