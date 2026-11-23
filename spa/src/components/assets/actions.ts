// What can be done to one asset (TCK-sf0w): the row's menu, its keys and
// the viewer's header all send one of these to the panel.

import type { AssetRow } from "../../api/types.ts";
import { isTextKind } from "../../lib/assetKind.ts";
import type { AssetIconName } from "./icons.ts";

export type AssetAction =
  | "open"
  | "copy"
  | "caption"
  | "rename"
  | "replace"
  | "edit"
  | "versions"
  | "download"
  | "remove";

export interface AssetMenuItem {
  action: AssetAction;
  icon: AssetIconName;
  label: string;
  /** The row's key for it. */
  key?: string;
}

/** Actions that change nothing: what a read-only ticket keeps. */
const READS: readonly AssetAction[] = ["open", "copy", "versions", "download"];

/** The menu of one asset, in order. */
export function menuItems(asset: AssetRow, readonly: boolean): AssetMenuItem[] {
  const items: AssetMenuItem[] = [
    { action: "open", icon: "eye", label: "Open", key: "↵" },
    { action: "copy", icon: "copy", label: "Copy reference", key: "c" },
    { action: "caption", icon: "pen", label: "Edit caption" },
    { action: "rename", icon: "pen", label: "Rename", key: "F2" },
    { action: "replace", icon: "swap", label: "Replace file…" },
    { action: "edit", icon: "code", label: "Edit text…" },
    { action: "versions", icon: "history", label: `Versions (${asset.version})` },
    { action: "download", icon: "down", label: "Download" },
    { action: "remove", icon: "trash", label: "Remove", key: "Del" },
  ];
  return items.filter(
    ({ action }) => (!readonly || READS.includes(action)) && (action !== "edit" || isTextKind(asset.kind)),
  );
}
