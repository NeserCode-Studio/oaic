import type { MusicSource } from "@/shared/music";
import { cn } from "@/lib/utils";

export function ProviderLogo({
  source,
  className,
}: {
  source: MusicSource;
  className?: string;
}) {
  return (
    <img
      src={source === "netease" ? "/netease-music.svg" : "/qq-music.svg"}
      alt=""
      aria-hidden="true"
      draggable={false}
      className={cn("size-4 object-contain select-none", className)}
    />
  );
}
