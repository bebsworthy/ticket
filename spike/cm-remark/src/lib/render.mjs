// mdast → DOM renderer for the cm-remark spike. Every text node it creates is
// registered as a leaf with its source span, so a DOM selection over the
// rendered output maps back to canonical-doc offsets deterministically
// (anchor.mjs does the mapping; this file only produces tracked DOM).
//
// Renderer rules that keep mapping exact:
//   - one DOM Text node per mdast text leaf (never merge adjacent leaves),
//   - no untracked text anywhere (list markers/quotes are CSS, not text),
//   - hard breaks are <br> (no text), images carry no mappable text.

import { unified } from 'unified';
import remarkParse from 'remark-parse';
import remarkGfm from 'remark-gfm';
import { canonicalizeDocument, alignLeaf } from './anchor.mjs';
import { extractLeaves } from './leaves.mjs';

export function parseCanonical(rawMarkdown) {
  const doc = canonicalizeDocument(rawMarkdown);
  const tree = unified().use(remarkParse).use(remarkGfm).parse(doc);
  return { doc, tree };
}

export function renderDocument(rawMarkdown, dom) {
  const { doc, tree } = parseCanonical(rawMarkdown);
  const { leaves: leafDescs, warnings } = extractLeaves(doc, tree);
  const document = dom;
  const root = document.createElement('div');
  root.className = 'md-render';

  let cursor = 0; // next unconsumed leaf descriptor (in document order)
  const blockStack = [];
  const leaves = [];

  const takeLeaf = (desc, el) => {
    const node = document.createTextNode(desc.rendered);
    const leaf = {
      node,
      srcStart: desc.srcStart,
      srcEnd: desc.srcEnd,
      align: alignLeaf(doc, desc.srcStart, desc.srcEnd, desc.rendered),
      block: blockStack[blockStack.length - 1] ?? root,
    };
    leaves.push(leaf);
    el.appendChild(node);
    return leaf;
  };

  // ---- inline -----------------------------------------------------------------

  const renderInline = (parent, nodes) => {
    for (const node of nodes ?? []) {
      switch (node.type) {
        case 'text':
        case 'inlineCode':
        case 'html': {
          const desc = leafDescs[cursor];
          cursor += 1;
          if (!desc) break;
          if (node.type === 'inlineCode') {
            const code = document.createElement('code');
            parent.appendChild(code);
            takeLeaf(desc, code);
          } else if (node.type === 'html') {
            const span = document.createElement('span');
            span.className = 'raw-inline';
            parent.appendChild(span);
            takeLeaf(desc, span);
          } else {
            takeLeaf(desc, parent);
          }
          break;
        }
        case 'strong': {
          const el = document.createElement('strong');
          parent.appendChild(el);
          renderInline(el, node.children);
          break;
        }
        case 'emphasis': {
          const el = document.createElement('em');
          parent.appendChild(el);
          renderInline(el, node.children);
          break;
        }
        case 'delete': {
          const el = document.createElement('del');
          parent.appendChild(el);
          renderInline(el, node.children);
          break;
        }
        case 'link': {
          const el = document.createElement('a');
          el.href = node.url ?? '#';
          if (node.title) el.title = node.title;
          parent.appendChild(el);
          renderInline(el, node.children);
          break;
        }
        case 'image': {
          const el = document.createElement('img');
          el.alt = node.alt ?? '';
          if (node.url) el.src = node.url;
          parent.appendChild(el);
          break;
        }
        case 'break': {
          parent.appendChild(document.createElement('br'));
          break;
        }
        default:
          renderInline(parent, node.children);
      }
    }
  };

  // ---- blocks -------------------------------------------------------------------

  const renderBlocks = (parent, nodes) => {
    for (const node of nodes ?? []) {
      switch (node.type) {
        case 'paragraph': {
          const el = document.createElement('p');
          parent.appendChild(el);
          withBlock(el, () => renderInline(el, node.children));
          break;
        }
        case 'heading': {
          const el = document.createElement(`h${Math.min(Math.max(node.depth ?? 1, 1), 6)}`);
          parent.appendChild(el);
          withBlock(el, () => renderInline(el, node.children));
          break;
        }
        case 'blockquote': {
          const el = document.createElement('blockquote');
          parent.appendChild(el);
          renderBlocks(el, node.children);
          break;
        }
        case 'list': {
          const el = document.createElement(node.ordered ? 'ol' : 'ul');
          if (node.ordered && typeof node.start === 'number' && node.start !== 1) {
            el.start = node.start;
          }
          parent.appendChild(el);
          for (const item of node.children ?? []) {
            const li = document.createElement('li');
            el.appendChild(li);
            renderBlocks(li, item.children);
          }
          break;
        }
        case 'code': {
          const pre = document.createElement('pre');
          const code = document.createElement('code');
          if (node.lang) code.className = `language-${node.lang}`;
          pre.appendChild(code);
          parent.appendChild(pre);
          const desc = leafDescs[cursor];
          cursor += 1;
          if (desc) withBlock(pre, () => takeLeaf(desc, code));
          break;
        }
        case 'table': {
          const table = document.createElement('table');
          parent.appendChild(table);
          const rows = node.children ?? [];
          const aligns = node.align ?? [];
          const renderRow = (row, cellTag, section) => {
            const tr = document.createElement('tr');
            section.appendChild(tr);
            (row.children ?? []).forEach((cell, i) => {
              const cellEl = document.createElement(cellTag);
              const align = aligns[i];
              if (align) cellEl.style.textAlign = align;
              tr.appendChild(cellEl);
              withBlock(cellEl, () => renderInline(cellEl, cell.children));
            });
          };
          if (rows.length > 0) {
            const thead = document.createElement('thead');
            table.appendChild(thead);
            renderRow(rows[0], 'th', thead);
          }
          if (rows.length > 1) {
            const tbody = document.createElement('tbody');
            table.appendChild(tbody);
            for (const row of rows.slice(1)) renderRow(row, 'td', tbody);
          }
          break;
        }
        case 'thematicBreak': {
          parent.appendChild(document.createElement('hr'));
          break;
        }
        case 'html': {
          const pre = document.createElement('pre');
          pre.className = 'raw-html';
          parent.appendChild(pre);
          const desc = leafDescs[cursor];
          cursor += 1;
          if (desc) withBlock(pre, () => takeLeaf(desc, pre));
          break;
        }
        default:
          // Unknown block: render nothing (no untracked text allowed).
          warnings.push(`unrendered block type: ${node.type}`);
      }
    }
  };

  const withBlock = (el, fn) => {
    blockStack.push(el);
    fn();
    blockStack.pop();
  };

  renderBlocks(root, tree.children);

  if (cursor !== leafDescs.length) {
    warnings.push(`leaf consumption mismatch: rendered ${cursor} of ${leafDescs.length}`);
  }
  return { root, doc, leaves, warnings };
}
