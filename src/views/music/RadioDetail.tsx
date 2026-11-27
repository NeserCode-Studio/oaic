import { useEffect, useMemo, useState } from "react";
import { Radio } from "lucide-react";
import { useParams } from "react-router";

import { useI18n } from "@/composables";
import { CoverImage } from "@/components/music/CoverImage";
import { VirtualSearchResults } from "@/components/music/VirtualSearchResults";
import { getRadio } from "@/lib/music-api";
import { MusicEmptyState, MusicPage } from "./MusicPage";
import type { RadioDetail, SourceId } from "@/shared/music";

const RADIO_PAGE_SIZE = 50;

export default function RadioDetail() {
  const { t } = useI18n();
  const params = useParams();
  const source = params.source;
  const nativeId = params.nativeId ?? "";
  const validSource = source === "netease" || source === "qq";
  const [detail, setDetail] = useState<RadioDetail | null>(null);
  const [error, setError] = useState(false);
  const [loading, setLoading] = useState(true);
  const id = useMemo<SourceId | null>(
    () => (validSource && nativeId ? { source, nativeId } : null),
    [nativeId, source, validSource]
  );

  useEffect(() => {
    if (!id) return;
    let active = true;
    setLoading(true);
    setError(false);
    void getRadio(id, { page: 1, limit: RADIO_PAGE_SIZE })
      .then((value) => {
        if (active) setDetail(value);
      })
      .catch(() => {
        if (active) setError(true);
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [id]);

  if (!id) {
    return (
      <MusicPage title={t("Music.optional.radio.title")}>
        <MusicEmptyState icon={Radio} title={t("Music.detail.invalid")} />
      </MusicPage>
    );
  }

  return (
    <MusicPage
      title={detail?.station.name ?? t("Music.optional.radio.title")}
      actions={loading ? <Radio className="size-4 animate-pulse" /> : null}
    >
      {detail ? (
        <>
          <section className="flex min-w-0 flex-wrap items-center gap-5 border-b pb-6">
            <CoverImage
              source={detail.station.id.source}
              url={detail.station.coverUrl}
              kind="track"
              className="size-28 rounded-md"
            />
            <div className="min-w-0 flex-1 basis-60">
              <h2 className="text-base font-semibold break-words">
                {detail.station.name}
              </h2>
              {detail.station.description ? (
                <p className="text-muted-foreground mt-2 text-sm leading-6 break-words">
                  {detail.station.description}
                </p>
              ) : null}
              {detail.station.programCount != null ? (
                <p className="text-muted-foreground mt-2 text-xs">
                  {t("Music.optional.radio.programCount").replace(
                    "{count}",
                    String(detail.station.programCount)
                  )}
                </p>
              ) : null}
            </div>
          </section>
          {detail.tracks.items.length > 0 ? (
            <VirtualSearchResults
              rows={detail.tracks.items.map((item) => ({
                kind: "track",
                item,
              }))}
            />
          ) : (
            <MusicEmptyState icon={Radio} title={t("Music.optional.empty")} />
          )}
        </>
      ) : error ? (
        <MusicEmptyState icon={Radio} title={t("Music.optional.failed")} />
      ) : null}
    </MusicPage>
  );
}
