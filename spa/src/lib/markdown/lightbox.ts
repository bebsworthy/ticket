// The markdown hosts' delegated image click (TCK-hg07): a click on a
// rendered markdown image (`img.md-img`) or a mermaid diagram
// (`.md-diagram img`) opens the shared Lightbox. An image inside a link
// stays a link (the click follows it, no lightbox).

export interface LightboxImage {
  src: string;
  alt: string;
  /** A diagram: paint a surface behind the (transparent) SVG. */
  diagram: boolean;
}

export function lightboxTarget(target: EventTarget | null): LightboxImage | null {
  if (!(target instanceof Element) || target.tagName !== "IMG") return null;
  const img = target as HTMLImageElement;
  const diagram = img.closest(".md-diagram") !== null;
  if (!diagram && !img.classList.contains("md-img")) return null;
  if (img.closest("a") !== null) return null;
  return { src: img.currentSrc || img.src, alt: img.alt, diagram };
}
