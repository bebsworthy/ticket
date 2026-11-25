<script lang="ts">
  // A document that is not there yet (TCK-xrwq): where it goes, and its text
  // in the document editor. Nothing is on disk before the first save. Until
  // then the text and its place are a draft, one per project. A save that is
  // refused, the name taken meanwhile too, keeps it and says why.
  import { onDestroy, tick, untrack } from "svelte";
  import { docCreate } from "../../api/projectDocs.ts";
  import { docHref, type DocIndex } from "../../lib/docLinks.ts";
  import { canonicalLineCount, clearDraft, EditorPane, loadDraft, persistDraft } from "../../lib/editor.svelte.ts";
  import { newDocPath, newDocRefusal, newFolders } from "../../lib/newDoc.ts";
  import { router } from "../../lib/router.svelte.ts";
  import { invalidate } from "../../state/queries.svelte.ts";
  import ProjectDocsEditor from "./ProjectDocsEditor.svelte";

  let {
    code,
    folder,
    index,
    tight,
    onDirty,
    onToast,
  }: {
    code: string;
    /** Where it was asked for. */
    folder: string;
    index: DocIndex;
    /** A narrow page. */
    tight: boolean;
    /** Whether there is text that is not saved. */
    onDirty: (unsaved: boolean) => void;
    onToast: (text: string) => void;
  } = $props();

  // Captured once: the page makes a new one per folder.
  const [project, home] = untrack(() => [code, folder] as const);
  const draft = `docs.new.${project}`;
  const pane = new EditorPane<string>(draft, "text");
  pane.onServerContent("");
  pane.stale = false; // there is no text to save over
  const restored = pane.dirty;
  let at = $state((restored ? loadDraft(draft, "folder") : null) ?? home);
  let name = $state((restored ? loadDraft(draft, "name") : null) ?? "");
  /** The text is a draft from before. */
  let kept = $state(restored);

  $effect(() => onDirty(pane.dirty));
  $effect(() => () => onDirty(false));
  $effect(() => {
    if (pane.dirty) {
      persistDraft(draft, "folder", at);
      persistDraft(draft, "name", name);
    } else {
      kept = false;
      clearDraft(draft, "folder");
      clearDraft(draft, "name");
    }
  });

  /** Nothing is saved yet, so it opens none. */
  const ignored: ReadonlySet<string> = new Set();
  const folders = $derived([...index.folders].sort());
  const path = $derived(newDocPath(at, name, index.folders));
  const made = $derived(newFolders(path, index.folders));
  /** What the server said to one path. */
  let answer = $state.raw<{ path: string; why: string } | null>(null);
  const refusal = $derived.by(() => {
    if (path === "") return null;
    return newDocRefusal(path, index) ?? (answer?.path === path ? answer.why : null);
  });
  const blocked = $derived(path === "" ? "It has no name yet" : (refusal ?? undefined));

  let nameField: HTMLInputElement | undefined = $state();
  $effect(() => {
    untrack(() => nameField?.focus({ preventScroll: true }));
  });

  function next(event: KeyboardEvent, to: () => HTMLElement | null | undefined): void {
    if (event.key !== "Enter" || event.isComposing) return;
    event.preventDefault();
    to()?.focus();
  }
  const source = (): HTMLElement | null => document.querySelector('[data-testid="editor-source"]');

  let saving = $state(false);
  let gone = false;
  onDestroy(() => (gone = true));

  async function save(): Promise<void> {
    if (saving || !pane.dirty) return;
    if (blocked !== undefined) {
      nameField?.focus();
      return;
    }
    saving = true;
    const asked = path;
    const sent = pane.draft;
    try {
      const created = await docCreate(project, { path: asked, content: sent });
      onToast(`${created.path}: created, ${canonicalLineCount(created.content ?? "")} lines`);
      void invalidate("/api/docs");
      if (gone) {
        // Left meanwhile, with a draft of what is now there.
        if (loadDraft(draft, "text") === sent) for (const part of ["text", "folder", "name"]) clearDraft(draft, part);
        return;
      }
      // What was typed in the meantime is an edit of the document.
      if (pane.draft !== sent) persistDraft(`docs.${project}`, created.path, pane.draft, created.content);
      forget();
      router.replace(docHref(project, created.path));
    } catch (cause) {
      const why = cause instanceof Error ? cause.message : String(cause);
      answer = { path: asked, why };
      onToast(`not created — draft kept: ${why}`);
    } finally {
      saving = false;
    }
    await tick(); // a disabled field takes no focus
    if (answer?.path === asked) nameField?.focus();
  }

  /** Not left to the effect: the page is gone before it runs. */
  function forget(): void {
    pane.revert();
    for (const part of ["folder", "name"]) clearDraft(draft, part);
  }

  function leave(): void {
    forget();
    router.replace(docHref(project, home));
  }

  function done(): void {
    if (pane.dirty) router.ask("This document is not created yet — leave the editor and lose it?", leave);
    else leave();
  }

  function onWindowKeydown(event: KeyboardEvent): void {
    if (event.altKey || !(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== "s") return;
    event.preventDefault();
    void save();
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />

<ProjectDocsEditor
  {code}
  path={path === "" ? home : path}
  {pane}
  {saving}
  {blocked}
  gone={false}
  comments={[]}
  {index}
  {ignored}
  {tight}
  onsave={() => void save()}
  ondone={done}
  {onToast}
>
  <div class="place" data-testid="docs-new">
    <label class="tk-field-label">
      Folder
      <input
        type="text"
        list="docs-new-folders"
        placeholder="project root"
        autocomplete="off"
        autocapitalize="off"
        spellcheck="false"
        data-testid="docs-new-folder"
        disabled={saving}
        bind:value={at}
        onkeydown={(event) => next(event, () => nameField)}
      />
    </label>
    <label class="tk-field-label">
      Name
      <input
        type="text"
        placeholder="name.md"
        autocomplete="off"
        autocapitalize="off"
        spellcheck="false"
        aria-describedby="docs-new-path"
        aria-invalid={refusal !== null}
        data-testid="docs-new-name"
        disabled={saving}
        bind:this={nameField}
        bind:value={name}
        onkeydown={(event) => next(event, source)}
      />
    </label>
    <datalist id="docs-new-folders">
      {#each folders as one (one)}<option value={one}></option>{/each}
    </datalist>
    <p id="docs-new-path" class:refused={refusal !== null} role="status" data-testid="docs-new-path">
      {#if path === ""}
        Created by the first save, with the folders it needs.
      {:else if refusal !== null}
        {refusal}
      {:else}
        <code>{path}</code>{#if made.length > 0}<span>new {made.length === 1 ? "folder" : "folders"}</span>{/if}
      {/if}
    </p>
    {#if kept && pane.dirty}
      <p data-testid="docs-new-kept">Your draft from before; Revert starts over.</p>
    {/if}
  </div>
</ProjectDocsEditor>

<style>
  .place {
    display: grid;
    gap: var(--tk-space-2) var(--tk-space-3);
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    padding: 12px 0 4px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
    min-width: 0;
  }
  input {
    background-color: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    min-width: 0;
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  input[aria-invalid="true"] {
    border-color: var(--tk-danger);
  }
  p {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    grid-column: 1 / -1;
    margin: 0;
    overflow-wrap: anywhere;
  }
  p.refused {
    color: var(--tk-danger);
  }
  code {
    color: var(--tk-text);
    font-family: var(--tk-font-mono);
  }
  span {
    margin-left: 8px;
  }
  @media (max-width: 48rem) {
    .place {
      grid-template-columns: minmax(0, 1fr);
      padding-top: 0;
    }
  }
</style>
