// How the links and images of a project document resolve (TCK-k59a).

import { docRawUrl } from "../api/projectDocs.ts";
import { resolveDocImage, resolveDocLink, type DocIndex } from "./docLinks.ts";
import type { PageHooks } from "./markdown/render.ts";

export function docPage(code: string, path: string, index: DocIndex): PageHooks {
  return {
    resolveLink: (href) => resolveDocLink(path, href, index),
    resolveImage: (src) => {
      const file = resolveDocImage(path, src);
      return file === null ? null : docRawUrl(code, file);
    },
  };
}
