<script lang="ts">
  // AssetRename (TCK-sf0w) — a rename in place: the stem is edited, the
  // extension kept; a taken name shows under the input and nothing moved.
  import { assetRename } from "../../api/assets.ts";
  import { ApiError } from "../../api/envelope.ts";
  import type { AssetRow } from "../../api/types.ts";
  import { splitName } from "../../lib/assetUpload.svelte.ts";
  import { invalidate } from "../../state/queries.svelte.ts";
  import InlineEdit from "./InlineEdit.svelte";

  let {
    ticketId,
    code,
    asset,
    onDone,
  }: {
    ticketId: string;
    code: string | null;
    asset: AssetRow;
    onDone: () => void;
  } = $props();

  const parts = $derived(splitName(asset.filename));

  async function save(text: string): Promise<void> {
    const stem = text.trim();
    const filename = `${stem}${parts.ext}`;
    if (stem !== "" && filename !== asset.filename) {
      try {
        await assetRename(ticketId, asset.id, filename, code);
      } catch (cause) {
        const taken = cause instanceof ApiError && cause.status === 409 ? takenBy(cause) : null;
        if (taken !== null) throw new Error(`${taken} is already taken by another asset`);
        throw cause;
      }
      await invalidate(`/api/tasks/${ticketId}`);
    }
    onDone();
  }

  /** The name another live asset has (null: some other conflict). */
  function takenBy(cause: ApiError): string | null {
    const details = cause.details as { filename?: unknown; asset?: unknown } | null;
    return typeof details?.filename === "string" && typeof details.asset === "string" ? details.filename : null;
  }
</script>

<InlineEdit
  value={parts.stem}
  label={`New name for ${asset.filename}`}
  testid={`asset-rename-input-${asset.id}`}
  suffix={parts.ext}
  mono
  {save}
  onCancel={onDone}
>
  Rename · links to this asset keep working
</InlineEdit>
