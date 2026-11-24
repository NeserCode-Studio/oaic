import { ListMusic } from "lucide-react";

import { useI18n } from "@/composables";
import { MusicEmptyState, MusicPage } from "./MusicPage";

export default function MusicPlaylists() {
  const { t } = useI18n();

  return (
    <MusicPage title={t("Music.nav.playlists")}>
      <MusicEmptyState icon={ListMusic} title={t("Music.playlists.empty")} />
    </MusicPage>
  );
}
