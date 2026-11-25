import { afterAll } from "vitest";

// jsdom has no layout engine: every element reports an EMPTY client-rects
// list, so the `tabbable` library (a bits-ui dependency, TCK-0069) treats
// every element as hidden — focus traps, focus restore, and roving
// tabindex all degrade. Report a rect for mounted elements so
// visibility-based focus logic behaves like a rendered page. (vitest-only:
// Playwright runs against a real browser via `just spa`.)
//
// Zero-size on purpose: nothing here may influence layout math — the
// floating-position tests assert coordinates computed from explicit
// stubs (see commentDoc.test.ts's Range.getBoundingClientRect), and
// bits-ui's own positioning uses real layout in the browser only.
if (typeof Element !== "undefined" && Element.prototype.getClientRects) {
	Element.prototype.getClientRects = function getClientRectsPatched(): DOMRectList {
		const computed = window.getComputedStyle(this);
		if (computed.display === "none" || computed.visibility === "hidden") {
			return emptyList();
		}
		return [new DOMRect(0, 0, 100, 10)] as unknown as DOMRectList;
	};
}

function emptyList(): DOMRectList {
	return { length: 0, item: () => null, [Symbol.iterator]: [][Symbol.iterator] } as unknown as DOMRectList;
}

// TCK-4mks: a modified click on a real `<a href>` that the SPA leaves to
// the browser makes jsdom attempt a cross-document navigation it cannot
// do. jsdom reports that on its VIRTUAL console — vitest's jsdom env builds
// the JSDOM with jsdom's default console (bound to Node's console before
// this file runs), so wrapping `console.error` here never sees it. The env
// exposes the JSDOM instance as `globalThis.jsdom`; listening on its
// virtual console turns the warning into an unhandled error, which fails
// the run. Tests that assert "the native default runs" go through
// `captureDefault` (tests/helpers.ts), which records the decision and then
// cancels the navigation.
interface JsdomHandle {
	virtualConsole: { on(event: "jsdomError", listener: (error: Error) => void): unknown };
}
const jsdomHandle = (globalThis as { jsdom?: JsdomHandle }).jsdom;
// Loud, not silent: a vitest upgrade that stops exposing the handle must
// not quietly disable the guard.
if (!jsdomHandle) throw new Error("setup-dom: globalThis.jsdom missing — the navigation guard cannot attach");
jsdomHandle.virtualConsole.on("jsdomError", (error) => {
	if (/Not implemented: navigation/.test(error.message)) {
		throw new Error(`jsdom tried to navigate (an uncancelled link default): ${error.message}`);
	}
});

// TCK-abyx: bits-ui resets the body's style 24 ms after a dialog is gone, and
// a file can end before that: the timer then fires without a document, an
// unhandled error. A longer timer made after it always fires after it, however
// late both are. Node's own `setTimeout`, whatever fakes a test left behind.
const { setTimeout: nodeSetTimeout } = globalThis;
afterAll(() => new Promise<void>((resolve) => void nodeSetTimeout(resolve, 30)));
