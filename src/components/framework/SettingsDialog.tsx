import { lazy, Suspense } from "react";
import { LoaderCircle, Settings2 } from "lucide-react";

import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { useI18n } from "@/composables";
import type { SettingsTab } from "@/contexts/settings";

const Settings = lazy(() => import("@/views/Settings"));

interface SettingsDialogProps {
  open: boolean;
  initialTab: SettingsTab;
  onOpenChange: (open: boolean) => void;
}

export default function SettingsDialog({
  open,
  initialTab,
  onOpenChange,
}: SettingsDialogProps) {
  const { t } = useI18n();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="flex h-[min(820px,88vh)] flex-col gap-0 overflow-hidden p-0 sm:max-w-5xl">
        <header className="bg-muted/40 flex items-center gap-3 border-b px-6 py-4">
          <span className="bg-primary/10 text-primary flex size-9 shrink-0 items-center justify-center rounded-lg">
            <Settings2 className="size-5" />
          </span>
          <div className="stack-1 min-w-0">
            <DialogTitle className="text-base leading-tight font-semibold">
              {t("Titlebar.menu.turnto.settings")}
            </DialogTitle>
            <DialogDescription className="truncate text-xs">
              {t("Settings.header.description")}
            </DialogDescription>
          </div>
        </header>

        <Suspense
          fallback={
            <div className="flex min-h-0 flex-1 items-center justify-center">
              <LoaderCircle
                className="text-muted-foreground size-5 animate-spin"
                aria-label={t("Settings.loading")}
              />
            </div>
          }
        >
          <Settings initialTab={initialTab} />
        </Suspense>
      </DialogContent>
    </Dialog>
  );
}
