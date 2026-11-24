import { ListOrdered } from "lucide-react";

import { useI18n } from "@/composables";
import { MusicEmptyState, MusicPage } from "./MusicPage";

export default function MusicQueue() {
  const { t } = useI18n();

  return (
    <MusicPage title={t("Music.queue.title")}>
      <MusicEmptyState icon={ListOrdered} title={t("Music.queue.empty")} />
    </MusicPage>
  );
}
