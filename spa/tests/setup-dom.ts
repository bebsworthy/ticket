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
