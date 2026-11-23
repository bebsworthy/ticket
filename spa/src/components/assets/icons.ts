// The asset line icons (TCK-sf0w), for the panel and the markdown embeds:
// 16-unit paths drawn in the text color.
import type { AssetKind } from "../../api/types.ts";

export type AssetIconName =
  | "copy"
  | "more"
  | "up"
  | "down"
  | "open"
  | "eye"
  | "pen"
  | "swap"
  | "trash"
  | "x"
  | "left"
  | "right"
  | "history"
  | "retry"
  | "warn"
  | "lock"
  | "file"
  | "code"
  | "flow"
  | "braces"
  | "doc"
  | "md";

export const ICON_PATHS: Record<AssetIconName, string> = {
  copy: "M6.5 5h6A1.5 1.5 0 0 1 14 6.5v6a1.5 1.5 0 0 1-1.5 1.5h-6A1.5 1.5 0 0 1 5 12.5v-6A1.5 1.5 0 0 1 6.5 5ZM11 5V3.5A1.5 1.5 0 0 0 9.5 2h-6A1.5 1.5 0 0 0 2 3.5v6A1.5 1.5 0 0 0 3.5 11H5",
  more: "M2.6 8a.9.9 0 1 0 1.8 0a.9.9 0 1 0-1.8 0M7.1 8a.9.9 0 1 0 1.8 0a.9.9 0 1 0-1.8 0M11.6 8a.9.9 0 1 0 1.8 0a.9.9 0 1 0-1.8 0",
  up: "M8 11V2.5M4.5 6 8 2.5 11.5 6M2.5 10.5v2A1.5 1.5 0 0 0 4 14h8a1.5 1.5 0 0 0 1.5-1.5v-2",
  down: "M8 2.5V11M4.5 7.5 8 11l3.5-3.5M2.5 10.5v2A1.5 1.5 0 0 0 4 14h8a1.5 1.5 0 0 0 1.5-1.5v-2",
  open: "M9 2.5h4.5V7M13.5 2.5 7.5 8.5M12 9.5v3A1.5 1.5 0 0 1 10.5 14h-7A1.5 1.5 0 0 1 2 12.5v-7A1.5 1.5 0 0 1 3.5 4h3",
  eye: "M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8ZM6 8a2 2 0 1 0 4 0a2 2 0 1 0-4 0",
  pen: "M10.5 2.5l3 3L6 13H3v-3z",
  swap: "M2.5 5.5h10M10 3l2.5 2.5L10 8M13.5 10.5h-10M6 8l-2.5 2.5L6 13",
  trash: "M2.5 4.5h11M6 4.5V3h4v1.5M4 4.5l.7 8.6a1 1 0 0 0 1 .9h4.6a1 1 0 0 0 1-.9l.7-8.6",
  x: "M4 4l8 8M12 4l-8 8",
  left: "M10 3 5 8l5 5",
  right: "M6 3l5 5-5 5",
  history: "M2.5 8a5.5 5.5 0 1 0 1.6-3.9M2.5 2.5v2.5H5M8 5v3l2 1.5",
  retry: "M13.5 8A5.5 5.5 0 1 1 11.9 4.1M13.5 2.5V5H11",
  warn: "M8 2 14.5 13.5h-13zM8 6.5v3M8 11.5v.01",
  lock: "M4.5 7h7A1.5 1.5 0 0 1 13 8.5v4a1.5 1.5 0 0 1-1.5 1.5h-7A1.5 1.5 0 0 1 3 12.5v-4A1.5 1.5 0 0 1 4.5 7ZM5.5 7V5a2.5 2.5 0 0 1 5 0v2",
  file: "M9.5 1.5H4A1.5 1.5 0 0 0 2.5 3v10A1.5 1.5 0 0 0 4 14.5h8a1.5 1.5 0 0 0 1.5-1.5V5.5zM9.5 1.5v4h4",
  code: "M5.5 4.5 2 8l3.5 3.5M10.5 4.5 14 8l-3.5 3.5",
  flow: "M2.5 2h3a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1h-3a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1ZM10.5 10h3a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1h-3a1 1 0 0 1-1-1v-2a1 1 0 0 1 1-1ZM4 6v3.5a1 1 0 0 0 1 1h4.5",
  braces: "M5.5 2.5H5a1.5 1.5 0 0 0-1.5 1.5v2.2L2 8l1.5 1.8V12A1.5 1.5 0 0 0 5 13.5h.5M10.5 2.5h.5A1.5 1.5 0 0 1 12.5 4v2.2L14 8l-1.5 1.8V12a1.5 1.5 0 0 1-1.5 1.5h-.5",
  doc: "M9.5 1.5H4A1.5 1.5 0 0 0 2.5 3v10A1.5 1.5 0 0 0 4 14.5h8a1.5 1.5 0 0 0 1.5-1.5V5.5zM5 8.5h6M5 11h4",
  md: "M3 3.5h10A1.5 1.5 0 0 1 14.5 5v6a1.5 1.5 0 0 1-1.5 1.5H3A1.5 1.5 0 0 1 1.5 11V5A1.5 1.5 0 0 1 3 3.5ZM4 10V6l2 2 2-2v4M11 6v4M9.5 8.5 11 10l1.5-1.5",
};

/** The icon on a kind's tile. */
export const KIND_ICONS: Record<AssetKind, AssetIconName> = {
  image: "file",
  svg: "flow",
  html: "code",
  markdown: "md",
  mermaid: "flow",
  json: "braces",
  pdf: "doc",
  text: "doc",
  other: "file",
};
