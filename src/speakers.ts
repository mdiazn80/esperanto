import type { Translate } from "./i18n";

/** Distinct hues that stay readable in light and dark mode (FR-10). */
const PALETTE = ["#2f7de1", "#e0559c", "#1f9e74", "#e07a1f", "#8b5cf6", "#0ea5b7", "#d64545", "#7a8b1f"];

export function speakerColor(id: number): string {
  return PALETTE[(id - 1 + PALETTE.length) % PALETTE.length];
}

export function speakerName(id: number, names: Record<number, string>, t: Translate): string {
  return names[id]?.trim() || t("speakerDefault", { n: id });
}
