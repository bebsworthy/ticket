// Comments resource — the TCK-0020 route table (comments.rs shapes).

import { request, withQuery } from "./envelope.ts";
import type { CommentListData, CommentView } from "./types.ts";

export function commentsList(
  id: string,
  filters: { status?: string; target?: string } = {},
): Promise<CommentListData> {
  return request(
    "GET",
    withQuery(`/api/tasks/${encodeURIComponent(id)}/comments`, filters),
  );
}

export function commentAdd(
  id: string,
  body: { target: string; from: string; to: string; text: string; src_text?: string },
): Promise<CommentView> {
  return request("POST", `/api/tasks/${encodeURIComponent(id)}/comments`, body);
}

export function commentEdit(id: string, cid: string, text: string): Promise<CommentView> {
  return request("PATCH", `/api/tasks/${encodeURIComponent(id)}/comments/${encodeURIComponent(cid)}`, { text });
}

export function commentSetStatus(
  id: string,
  cid: string,
  status: "open" | "closed",
): Promise<CommentView> {
  return request(
    "PATCH",
    `/api/tasks/${encodeURIComponent(id)}/comments/${encodeURIComponent(cid)}`,
    { status },
  );
}

export function commentDelete(id: string, cid: string): Promise<unknown> {
  return request(
    "DELETE",
    `/api/tasks/${encodeURIComponent(id)}/comments/${encodeURIComponent(cid)}`,
  );
}
