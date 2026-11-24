import Settings from "@/views/Settings";
import { useI18n } from "@/composables";
import { MusicPage } from "./MusicPage";

export default function MusicSettings() {
  const { t } = useI18n();

  return (
    <MusicPage title={t("Music.nav.settings")}>
      <Settings />
    </MusicPage>
  );
}
