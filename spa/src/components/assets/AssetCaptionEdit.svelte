<script lang="ts">
  // AssetCaptionEdit (TCK-sf0w) — a caption edited in place: Enter saves
  // (empty clears it to null), Esc cancels; a refused save says why and
  // keeps the text. In the panel's row and in the viewer's footer.
  import { assetSetCaption } from "../../api/assets.ts";
  import type { AssetRow } from "../../api/types.ts";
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

  async function save(text: string): Promise<void> {
    const next = text.trim() === "" ? null : text.trim();
    if (next !== asset.caption) {
      await assetSetCaption(ticketId, asset.id, next, code);
      await invalidate(`/api/tasks/${ticketId}`);
    }
    onDone();
  }
</script>

<InlineEdit
  value={asset.caption ?? ""}
  label={`Caption for ${asset.filename}`}
  testid={`asset-caption-input-${asset.id}`}
  {save}
  onCancel={onDone}
>
  <kbd class="tk-kbd">Enter</kbd> save · <kbd class="tk-kbd">Esc</kbd> cancel · empty clears
</InlineEdit>
