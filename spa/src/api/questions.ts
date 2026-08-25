// Questions resource — the TCK-0020 route table (questions.rs shapes).

import { request, withQuery } from "./envelope.ts";
import type { QuestionListData, QuestionView } from "./types.ts";

export interface NewQuestion {
  question: string;
  suggestions?: Array<{ text: string }>;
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

export function questionResolve(id: string, qid: string): Promise<QuestionView> {
  return request(
    "POST",
    `/api/tasks/${encodeURIComponent(id)}/questions/${encodeURIComponent(qid)}/resolve`,
    undefined,
  );
}
