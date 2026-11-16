// Questions resource — the TCK-0020 route table (questions.rs shapes) plus
// the project-wide inbox join (TCK-0027's GET /api/questions).

import { request, withQuery } from "./envelope.ts";
import type {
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
  statuses: Array<"open" | "answered" | "resolved">,
): Promise<QuestionInboxData> {
  return request("GET", withQuery("/api/questions", { status: statuses }));
}

export function questionsList(
  id: string,
  status?: "open" | "answered" | "resolved",
): Promise<QuestionListData> {
  return request(
    "GET",
    withQuery(`/api/tasks/${encodeURIComponent(id)}/questions`, { status }),
  );
}

export function questionAdd(
  id: string,
  body: NewQuestion | NewQuestion[],
): Promise<{ ticket: string; added: number; open: number; rows: QuestionView[] }> {
  return request("POST", `/api/tasks/${encodeURIComponent(id)}/questions`, body);
}

export function questionApprove(id: string, qid: string, suggestion: number): Promise<QuestionView> {
  return request(
    "POST",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/approve`,
    { suggestion },
  );
}

export function questionAnswer(id: string, qid: string, text: string): Promise<QuestionView> {
  return request(
    "POST",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/answer`,
    { text },
  );
}

/** TCK-0106: resolved → answered (open when no answer text is left),
 * approvals cleared — the way to change a decision of record. */
export function questionReopen(id: string, qid: string): Promise<QuestionView> {
  return request(
    "POST",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/reopen`,
    undefined,
  );
}

export function questionResolve(id: string, qid: string): Promise<QuestionView> {
  return request(
    "POST",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/resolve`,
    undefined,
  );
}

/** TCK-6cbv: withdraw approval `suggestion` (1-based), or every approval
 * without it — the question is open again when nothing remains. */
export function questionUnapprove(id: string, qid: string, suggestion?: number): Promise<QuestionView> {
  const base = `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/approve`;
  return request("DELETE", suggestion === undefined ? base : `${base}/${suggestion}`, undefined);
}

/** TCK-6cbv: clear the free answer. */
export function questionUnanswer(id: string, qid: string): Promise<QuestionView> {
  return request(
    "DELETE",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/answer`,
    undefined,
  );
}

/** TCK-6cbv: hand an open question back to the agent ("need more
 * context"), with an optional note. */
export function questionClarify(id: string, qid: string, note?: string): Promise<QuestionView> {
  return request(
    "POST",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/clarify`,
    note !== undefined && note.trim().length > 0 ? { note } : {},
  );
}

/** TCK-6cbv: withdraw the clarify request. */
export function questionUnclarify(id: string, qid: string): Promise<QuestionView> {
  return request(
    "DELETE",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/clarify`,
    undefined,
  );
}
