import { Sun, Moon } from "lucide-react";
import { useContext } from "react";

import { ThemeContext } from "@/contexts/theme";

export function ThemeModeIcon() {
  const { theme } = useContext(ThemeContext);

  return theme === "dark" ? (
    <Sun className="titlebar-op-icon" />
  ) : (
    <Moon className="titlebar-op-icon" />
  );
}
