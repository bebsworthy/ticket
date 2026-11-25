// How the links and images of a project document resolve (TCK-k59a).

import { docRawUrl } from "../api/projectDocs.ts";
import { resolveDocImage, resolveDocLink, type DocIndex } from "./docLinks.ts";
import type { PageHooks } from "./markdown/render.ts";

/** `ignored`: the files git ignores that the document opens. */
export function docPage(code: string, path: string, index: DocIndex, ignored: ReadonlySet<string>): PageHooks {
  return {
    resolveLink: (href) => resolveDocLink(path, href, index, ignored),
    resolveImage: (src) => {
      const file = resolveDocImage(path, src);
      return file === null ? null : docRawUrl(code, file, ignored.has(file) ? path : undefined);
    },
  };
}
