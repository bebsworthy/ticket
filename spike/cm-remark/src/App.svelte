<script>
  import { onMount } from 'svelte';
  import { EditorView, basicSetup } from 'codemirror';
  import { markdown } from '@codemirror/lang-markdown';
  import { EditorState } from '@codemirror/state';
  import { FIXTURE_MD } from './lib/fixture.mjs';
  import { renderDocument } from './lib/render.mjs';
  import { RenderContext, applyHighlight, applyDriftNotice } from './lib/anchor.mjs';

  let renderedPane; // rendered output host
  let sourcePane; // CodeMirror host
  let result = null; // last selection → anchor JSON
  let notice = '';

  const DEMO_SPAN = { from: 'L3-C1', to: 'L5-C46' }; // whole intro paragraph incl. hard break

  let ctx = null;
  let cmView = null;

  // (Re)render the preview from the current CM6 doc and rebuild the
  // selection-mapping context over the fresh DOM.
  function renderFresh() {
    const source = cmView ? cmView.state.doc.toString() : FIXTURE_MD;
    const { root, doc, leaves, warnings } = renderDocument(source, document);
    renderedPane.replaceChildren(root);
    ctx = new RenderContext(doc, leaves);
    notice = warnings.length ? `renderer warnings: ${warnings.join('; ')}` : '';
  }

  function onSelection() {
    const sel = document.getSelection();
    if (!sel || sel.rangeCount === 0 || !ctx) return;
    const range = sel.getRangeAt(0);
    if (!renderedPane.contains(range.startContainer) || range.collapsed) return;
    result = ctx.selectionToAnchor(range);
  }

  function highlightDemo() {
    const marks = applyHighlight(
      ctx,
      () => {
        const m = document.createElement('mark');
        m.className = 'anchor-highlight';
        return m;
      },
      DEMO_SPAN.from,
      DEMO_SPAN.to,
    );
    notice = marks.length
      ? `highlighted ${marks.length} piece(s) for ${DEMO_SPAN.from}→${DEMO_SPAN.to}`
      : `no rendered text intersects ${DEMO_SPAN.from}→${DEMO_SPAN.to}`;
  }

  function showDrifted() {
    applyDriftNotice(
      ctx,
      (id, from, to) => {
        const aside = document.createElement('aside');
        aside.className = 'drift-notice';
        aside.textContent = `⚠ comment ${id} drifted — its anchor no longer matches this revision (was ${from}→${to}); no highlight shown.`;
        return aside;
      },
      DEMO_SPAN.from,
      DEMO_SPAN.to,
      'c-000123',
    );
    notice = 'drifted rendering: no highlight, inline notice beside the block.';
  }

  function reset() {
    renderFresh();
    result = null;
    notice = '';
  }

  onMount(() => {
    cmView = new EditorView({
      state: EditorState.create({
        doc: FIXTURE_MD,
        extensions: [
          basicSetup,
          markdown(),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) renderFresh();
          }),
        ],
      }),
      parent: sourcePane,
    });
    renderFresh();
    document.addEventListener('selectionchange', onSelection);
    return () => document.removeEventListener('selectionchange', onSelection);
  });
</script>

<div class="layout">
  <header>
    <h1>TCK-0022 spike — CodeMirror 6 + remark-position preview (Svelte)</h1>
    <p>
      Select text in the <strong>rendered</strong> pane (right). The selection maps to a
      char-based <code>L-C</code> span on the canonicalized document and prints as
      <code>{"{'from','to','src_text'}"}</code> — the CLI's exact semantics. Editing the
      source (left) re-renders and re-maps.
    </p>
    <div class="controls">
      <button on:click={highlightDemo}>Highlight demo span {DEMO_SPAN.from}→{DEMO_SPAN.to}</button>
      <button on:click={showDrifted}>Show drifted rendering</button>
      <button on:click={reset}>Reset</button>
      {#if notice}<span class="notice">{notice}</span>{/if}
    </div>
  </header>
  <main>
    <section class="pane">
      <h2>Source (CodeMirror 6)</h2>
      <div class="cm-host" bind:this={sourcePane}></div>
    </section>
    <section class="pane">
      <h2>Rendered (selection → anchor)</h2>
      <div class="render-host" bind:this={renderedPane}></div>
    </section>
  </main>
  <footer>
    <h2>Anchor output</h2>
    <pre class="result">{JSON.stringify(result, null, 2)}</pre>
  </footer>
</div>

<style>
  .layout { display: grid; gap: 1rem; padding: 1rem; font-family: system-ui, sans-serif; }
  header p { max-width: 72ch; }
  .controls { display: flex; gap: 0.5rem; align-items: center; flex-wrap: wrap; }
  .notice { color: #946300; }
  main { display: grid; grid-template-columns: 1fr 1fr; gap: 1rem; align-items: start; }
  .pane { border: 1px solid #ccc; border-radius: 6px; padding: 0.5rem; min-height: 300px; max-height: 70vh; overflow: auto; }
  .cm-host { min-height: 400px; }
  .result { background: #f6f6f6; border: 1px solid #ddd; padding: 0.5rem; min-height: 3rem; }
  :global(.md-render) { line-height: 1.5; }
  :global(.anchor-highlight) { background: #ffe89e; border-radius: 2px; }
  :global(.drift-notice) { background: #fde8e8; border-left: 3px solid #c0392b; padding: 0.4rem 0.6rem; color: #5c1a12; font-size: 0.9em; }
</style>
