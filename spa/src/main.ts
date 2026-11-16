// The SPA entry point (TCK-0023): design tokens first (plain CSS custom
// properties — no runtime CSS-in-JS, spec bundle-discipline rule), then the
// Svelte 5 app shell onto #app (index.html). Routing is hand-rolled history
// API (lib/router.svelte.ts) — deep links are served by `ticket serve`'s
// history fallback (TCK-0019), so nothing here bootstraps a URL.
import { mount } from "svelte";
import "./design/tokens.css";
import "./design/markdown-media.css";
import App from "./App.svelte";

const target = document.getElementById("app");
if (target === null) {
  throw new Error("SPA mount point #app missing from index.html");
}
mount(App, { target });
