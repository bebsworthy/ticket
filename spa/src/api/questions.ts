// Questions resource — the TCK-0020 route table (questions.rs shapes) plus
// the project-wide inbox join (TCK-0027's GET /api/questions), and every
// project's at once (TCK-st5d).
//
// Every project function takes the project `code` first and explicitly:
// the cross-project inbox answers rows of any project from one page, so
// "the active route's project" is not a safe default here.

import { globalRequest, request, withQuery } from "./envelope.ts";
import type {
  GlobalInboxData,
  QuestionInboxData,
  QuestionListData,
  QuestionView,
} from "./types.ts";

export interface NewQuestion {
  question: string;
  suggestions?: Array<{ text: string }>;
}

/** `GET /api/questions?status=…` — the project-wide inbox join (one call:
 * every ticket's questions, oldest first, ticket id + title per row). */
export function questionsInbox(
  code: string,
  statuses: Array<"open" | "answered" | "resolved">,
): Promise<QuestionInboxData> {
  return request("GET", withQuery("/api/questions", { status: statuses }), undefined, code);
}

/** TCK-st5d: the GLOBAL `GET /api/questions?status=…` — every project's
 * inbox rows, each with its `project`. */
export function allQuestions(
  statuses: Array<"open" | "answered" | "resolved">,
): Promise<GlobalInboxData> {
  return globalRequest("GET", withQuery("/api/questions", { status: statuses }));
}

export function questionsList(
  code: string,
  id: string,
  status?: "open" | "answered" | "resolved",
): Promise<QuestionListData> {
  return request(
    "GET",
    withQuery(`/api/tasks/${encodeURIComponent(id)}/questions`, { status }),
    undefined,
    code,
  );
}

export function questionAdd(
  code: string,
  id: string,
  body: NewQuestion | NewQuestion[],
): Promise<{ ticket: string; added: number; open: number; rows: QuestionView[] }> {
  return request("POST", `/api/tasks/${encodeURIComponent(id)}/questions`, body, code);
}

export function questionApprove(code: string, id: string, qid: string, suggestion: number): Promise<QuestionView> {
  return request(
    "POST",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/approve`,
    { suggestion },
    code,
  );
}

export function questionAnswer(code: string, id: string, qid: string, text: string): Promise<QuestionView> {
  return request(
    "POST",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/answer`,
    { text },
    code,
  );
}

/** TCK-0106: resolved → answered (open when no answer text is left),
 * approvals cleared — the way to change a decision of record. */
export function questionReopen(code: string, id: string, qid: string): Promise<QuestionView> {
  return request(
    "POST",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/reopen`,
    undefined,
    code,
  );
}

export function questionResolve(code: string, id: string, qid: string): Promise<QuestionView> {
  return request(
    "POST",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/resolve`,
    undefined,
    code,
  );
}

/** TCK-6cbv: withdraw approval `suggestion` (1-based), or every approval
 * without it — the question is open again when nothing remains. */
export function questionUnapprove(code: string, id: string, qid: string, suggestion?: number): Promise<QuestionView> {
  const base = `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/approve`;
  return request("DELETE", suggestion === undefined ? base : `${base}/${suggestion}`, undefined, code);
}

/** TCK-6cbv: clear the free answer. */
export function questionUnanswer(code: string, id: string, qid: string): Promise<QuestionView> {
  return request(
    "DELETE",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/answer`,
    undefined,
    code,
  );
}

/** TCK-6cbv: hand an open question back to the agent ("need more
 * context"), with an optional note. */
export function questionClarify(code: string, id: string, qid: string, note?: string): Promise<QuestionView> {
  return request(
    "POST",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/clarify`,
    note !== undefined && note.trim().length > 0 ? { note } : {},
    code,
  );
}

/** TCK-6cbv: withdraw the clarify request. */
export function questionUnclarify(code: string, id: string, qid: string): Promise<QuestionView> {
  return request(
    "DELETE",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/clarify`,
    undefined,
    code,
  );
}
