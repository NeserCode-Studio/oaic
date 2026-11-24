import { Heart } from "lucide-react";

import { useI18n } from "@/composables";
import { MusicEmptyState, MusicPage } from "./MusicPage";

export default function MusicLibrary() {
  const { t } = useI18n();

  return (
    <MusicPage title={t("Music.nav.library")}>
      <MusicEmptyState icon={Heart} title={t("Music.library.empty")} />
    </MusicPage>
  );
}
