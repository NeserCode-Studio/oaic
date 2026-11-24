import { Download } from "lucide-react";

import { useI18n } from "@/composables";
import { MusicEmptyState, MusicPage } from "./MusicPage";

export default function MusicDownloads() {
  const { t } = useI18n();

  return (
    <MusicPage title={t("Music.nav.downloads")}>
      <MusicEmptyState icon={Download} title={t("Music.downloads.empty")} />
    </MusicPage>
  );
}
