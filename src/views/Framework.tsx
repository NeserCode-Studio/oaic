import { useContext } from "react";
import { useI18n } from "@/composables";
import { NavigatorContext } from "@/contexts/navigator";
import { Button } from "@/components/ui/button";
import { openExternalUrl } from "@/lib/external-links";
import { ArrowLeft, ExternalLink } from "lucide-react";

const TECH_KEYS = [
  "vite",
  "react",
  "typescript",
  "tailwind",
  "tauri",
  "radix",
  "react-router",
  "zod",
  "ahooks",
] as const;

export default function Framework() {
  const { t } = useI18n();
  const { navigator } = useContext(NavigatorContext);

  return (
    <div className="view-framework">
      <div className="mb-6 flex flex-row items-start justify-between gap-4">
        <div className="flex min-w-0 flex-col">
          <h1 className="text-foreground mb-2 text-2xl font-bold">
            {t("Framework.title")}
          </h1>
          <p className="text-muted-foreground text-sm">
            {t("Framework.intro")}
          </p>
        </div>
        <Button
          variant="outline"
          size="sm"
          className="shrink-0"
          onClick={() => navigator("/")}
        >
          <ArrowLeft className="icon-md" />
          {t("Command.turnto.home")}
        </Button>
      </div>

      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        {TECH_KEYS.map((key) => (
          <button
            key={key}
            type="button"
            onClick={() => {
              void openExternalUrl(t(`Framework.card.${key}.url`)).catch(
                () => undefined
              );
            }}
            className="focus-visible:ring-ring border-border bg-card text-card-foreground hover:border-primary/50 flex flex-row items-center gap-3 rounded-lg border p-4 text-left transition-all duration-150 ease-in-out hover:shadow-md focus-visible:ring-2 focus-visible:ring-offset-2 focus-visible:outline-none"
          >
            <div className="flex min-w-0 flex-col gap-0.5">
              <span className="text-card-foreground flex items-center gap-1 text-sm font-semibold">
                {t(`Framework.card.${key}.name`)}
                <ExternalLink className="text-muted-foreground h-3 w-3" />
              </span>
              <span className="text-muted-foreground text-xs leading-snug">
                {t(`Framework.card.${key}.description`)}
              </span>
            </div>
          </button>
        ))}
      </div>
    </div>
  );
}
