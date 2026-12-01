import type { ReactNode } from "react";
import type { LucideIcon } from "lucide-react";

export function MusicPage({
  title,
  children,
  leading,
  actions,
}: {
  title: string;
  children: ReactNode;
  leading?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="mx-auto flex w-full max-w-6xl flex-col gap-6 px-6 py-6">
      <header className="bg-background sticky top-0 z-20 -ml-6 flex min-h-16 flex-wrap items-center justify-between gap-4 py-3 pl-6">
        <div className="flex min-w-0 items-center gap-2">
          {leading}
          <h1 className="min-w-0 text-xl font-semibold break-words">{title}</h1>
        </div>
        {actions}
      </header>
      {children}
    </div>
  );
}

export function MusicEmptyState({
  icon: Icon,
  title,
}: {
  icon: LucideIcon;
  title: string;
}) {
  return (
    <div className="bg-muted/20 flex min-h-48 flex-col items-center justify-center gap-3 rounded-lg px-6 py-10 text-center">
      <Icon className="text-muted-foreground size-7" />
      <p className="text-muted-foreground text-sm">{title}</p>
    </div>
  );
}
