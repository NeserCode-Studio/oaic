import { useRef, useState, type ChangeEvent } from "react";
import { Download, LoaderCircle, Upload } from "lucide-react";

import { useI18n, useToast } from "@/composables";
import { SettingItemGroup } from "@/components/SettingItems";
import { Button } from "@/components/ui/button";
import {
  exportAppSettingsFile,
  importAppSettingsFile,
  settingsTransferErrorCode,
} from "@/lib/settings-transfer";

const MAX_SETTINGS_FILE_BYTES = 1024 * 1024;

export default function SettingsTransferSetting() {
  const { t } = useI18n();
  const toast = useToast({ duration: 2600 });
  const inputRef = useRef<HTMLInputElement | null>(null);
  const [busy, setBusy] = useState<"export" | "import" | null>(null);

  const exportSettings = async () => {
    if (busy) return;
    setBusy("export");
    try {
      const path = await exportAppSettingsFile();
      if (path) {
        toast.success("Settings.items.settings-transfer.exported", {
          description: path,
        });
      }
    } catch (reason) {
      toast.error("Settings.items.settings-transfer.failed", {
        description: settingsTransferErrorCode(reason),
      });
    } finally {
      setBusy(null);
    }
  };

  const importSettings = async (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file || busy) return;
    if (file.size > MAX_SETTINGS_FILE_BYTES) {
      toast.error("Settings.items.settings-transfer.failed", {
        description: "settings_import_too_large",
      });
      return;
    }

    setBusy("import");
    try {
      await importAppSettingsFile(await file.text());
      toast.success("Settings.items.settings-transfer.imported");
      window.setTimeout(() => window.location.reload(), 700);
    } catch (reason) {
      toast.error("Settings.items.settings-transfer.failed", {
        description: settingsTransferErrorCode(reason),
      });
      setBusy(null);
    }
  };

  return (
    <SettingItemGroup
      title={t("Settings.groups.settings-transfer.title")}
      description={t("Settings.groups.settings-transfer.description")}
    >
      <div className="border-border/60 bg-card rounded-xl border p-4">
        <div className="flex flex-col gap-3 sm:flex-row sm:items-start">
          <div className="stack-1 min-w-0 flex-1">
            <p className="text-sm font-medium">
              {t("Settings.items.settings-transfer.title")}
            </p>
            <p className="text-muted-xs">
              {t("Settings.items.settings-transfer.description")}
            </p>
            <p className="text-muted-xs">
              {t("Settings.items.settings-transfer.excluded")}
            </p>
          </div>
          <div className="flex flex-wrap gap-2 sm:shrink-0 sm:justify-end">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={busy !== null}
              onClick={() => void exportSettings()}
            >
              {busy === "export" ? (
                <LoaderCircle className="animate-spin" />
              ) : (
                <Download />
              )}
              {t("Settings.items.settings-transfer.export")}
            </Button>
            <Button
              type="button"
              size="sm"
              disabled={busy !== null}
              onClick={() => inputRef.current?.click()}
            >
              {busy === "import" ? (
                <LoaderCircle className="animate-spin" />
              ) : (
                <Upload />
              )}
              {t("Settings.items.settings-transfer.import")}
            </Button>
          </div>
        </div>
        <input
          ref={inputRef}
          type="file"
          accept=".json,application/json"
          className="hidden"
          tabIndex={-1}
          aria-hidden="true"
          onChange={(event) => void importSettings(event)}
        />
      </div>
    </SettingItemGroup>
  );
}
