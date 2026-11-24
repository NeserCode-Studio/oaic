import { ArrowLeft, Music2 } from "lucide-react";
import { useLocation, useNavigate } from "react-router";

import { useI18n } from "@/composables";
import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import { MusicEmptyState, MusicPage } from "./MusicPage";

export default function NowPlaying() {
  const { t } = useI18n();
  const navigate = useNavigate();
  const location = useLocation();

  const goBack = () => {
    if (location.key === "default") {
      navigate("/");
    } else {
      navigate(-1);
    }
  };

  return (
    <MusicPage
      title={t("Music.nav.nowPlaying")}
      leading={
        <Tooltip content={t("Music.player.back")}>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="size-8"
            aria-label={t("Music.player.back")}
            onClick={goBack}
          >
            <ArrowLeft />
          </Button>
        </Tooltip>
      }
    >
      <MusicEmptyState icon={Music2} title={t("Music.player.noTrack")} />
    </MusicPage>
  );
}
