import React, { useCallback, useEffect, useRef, useState } from 'react';
import { MilkdownProvider, useEditor, useInstance } from '@milkdown/react';
import { Editor, rootCtx, defaultValueCtx, editorViewCtx } from '@milkdown/kit/core';
import { commonmark } from '@milkdown/kit/preset/commonmark';
import { gfm } from '@milkdown/kit/preset/gfm';
import { FIXTURE_MD } from './lib/fixture.mjs';
import { attachAnchorAPI } from './lib/milkdown-anchor.mjs';

const DEMO_SPAN = { from: 'L3-C1', to: 'L5-C46' };

function MilkdownEditor({ onReady }) {
  useEditor((root) =>
    Editor.make()
      .config((ctx) => {
        ctx.set(rootCtx, root);
        ctx.set(defaultValueCtx, FIXTURE_MD);
      })
      .use(commonmark)
      .use(gfm),
  );
  const [loading, getInstance] = useInstance();
  useEffect(() => {
    if (loading) return;
    const editor = getInstance();
    if (!editor) return;
    const view = editor.action((ctx) => ctx.get(editorViewCtx));
    const api = attachAnchorAPI(view, FIXTURE_MD);
    onReady({ view, ...api });
  }, [loading, getInstance, onReady]);
  return null;
}

export default function App() {
  const hostRef = useRef(null);
  const apiRef = useRef(null);
  const [result, setResult] = useState(null);
  const [notice, setNotice] = useState('');
  const [stale, setStale] = useState(false);

  const onReady = useCallback(({ view, ...api }) => {
    apiRef.current = api;
    const host = hostRef.current;
    // Any edit invalidates the position bridge (the drift caveat): flag it.
    host.addEventListener('keydown', () => setStale(true), { once: true });
    document.addEventListener('selectionchange', () => {
      const sel = document.getSelection();
      if (!sel || sel.rangeCount === 0 || !apiRef.current) return;
      const range = sel.getRangeAt(0);
      if (!view.dom.contains(range.startContainer) || range.collapsed) return;
      try {
        setResult(apiRef.current.selectionToAnchor(range));
      } catch {
        // selection outside the mapped area
      }
    });
  }, []);

  const highlightDemo = () => {
    const api = apiRef.current;
    if (!api) return;
    const marks = api.highlight(DEMO_SPAN.from, DEMO_SPAN.to, () => {
      const m = document.createElement('mark');
      m.className = 'anchor-highlight';
      return m;
    });
    setNotice(marks.length
      ? `highlighted ${marks.length} piece(s) for ${DEMO_SPAN.from}→${DEMO_SPAN.to} (demo-grade DOM wrap; production = ProseMirror decorations)`
      : `no rendered text intersects ${DEMO_SPAN.from}→${DEMO_SPAN.to}`);
  };

  const showDrifted = () => {
    const api = apiRef.current;
    if (!api) return;
    api.driftNotice(DEMO_SPAN.from, DEMO_SPAN.to, 'c-000123', (id, from, to) => {
      const aside = document.createElement('aside');
      aside.className = 'drift-notice';
      aside.textContent = `⚠ comment ${id} drifted — its anchor no longer matches this revision (was ${from}→${to}); no highlight shown.`;
      return aside;
    });
    setNotice('drifted rendering: no highlight, inline notice beside the block.');
  };

  return (
    <MilkdownProvider>
      <div className="layout">
        <header>
          <h1>TCK-0022 spike — Milkdown + @milkdown/react</h1>
          <p>
            Select text in the editor below. The selection maps through ProseMirror
            (<code>posAtDOM</code>) → the verified position bridge → char-based
            <code>L-C</code> anchors on the canonicalized document — the CLI's exact
            semantics. Editing invalidates the bridge (positions drift) — reload to
            re-map; the ADR's risk section covers incremental tracking.
          </p>
          <div className="controls">
            <button onClick={highlightDemo}>Highlight demo span {DEMO_SPAN.from}→{DEMO_SPAN.to}</button>
            <button onClick={showDrifted}>Show drifted rendering</button>
            {stale && <span className="stale">edited — bridge stale, reload to re-map</span>}
            {notice && <span className="notice">{notice}</span>}
          </div>
        </header>
        <main>
          <section className="pane">
            <h2>Milkdown editor (React binding)</h2>
            <div className="editor-host" ref={hostRef}>
              <MilkdownEditor onReady={onReady} />
            </div>
          </section>
        </main>
        <footer>
          <h2>Anchor output</h2>
          <pre className="result">{JSON.stringify(result, null, 2)}</pre>
        </footer>
      </div>
    </MilkdownProvider>
  );
}
