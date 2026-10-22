// Snippet highlight markers (TCK-0095): the server's FTS5 `«…»` markers
// split into text/mark segments (rendered as <mark> by SnippetText), with
// stray guillemets kept literal and the plain form marker-free.

import { describe, expect, it } from "vitest";
import { snippetPlain, snippetSegments } from "../src/lib/snippet.ts";

describe("snippetSegments (TCK-0095)", () => {
  it("splits each «hit» into a mark segment", () => {
    expect(snippetSegments("Exponential «backoff» for «sync» retries")).toEqual([
      { text: "Exponential ", mark: false },
      { text: "backoff", mark: true },
      { text: " for ", mark: false },
      { text: "sync", mark: true },
      { text: " retries", mark: false },
    ]);
  });

  it("keeps the ellipses and leading/trailing hits", () => {
    expect(snippetSegments("«sync»…")).toEqual([
      { text: "sync", mark: true },
      { text: "…", mark: false },
    ]);
    expect(snippetSegments("…the «zorglub»")).toEqual([
      { text: "…the ", mark: false },
      { text: "zorglub", mark: true },
    ]);
  });

  it("merges adjacent hits and drops empty ones", () => {
    expect(snippetSegments("«a»«b» c «»")).toEqual([
      { text: "ab", mark: true },
      { text: " c ", mark: false },
    ]);
  });

  it("an unmarked snippet is one text segment; empty is none", () => {
    expect(snippetSegments("plain text")).toEqual([{ text: "plain text", mark: false }]);
    expect(snippetSegments("")).toEqual([]);
  });

  it("stray markers stay literal; an unclosed hit runs to the end", () => {
    expect(snippetSegments("a » b")).toEqual([{ text: "a » b", mark: false }]);
    expect(snippetSegments("«x « y» z")).toEqual([
      { text: "x « y", mark: true },
      { text: " z", mark: false },
    ]);
    expect(snippetSegments("lead «open")).toEqual([
      { text: "lead ", mark: false },
      { text: "open", mark: true },
    ]);
  });

  it("never interprets markup — angle brackets are plain text", () => {
    expect(snippetSegments("«<b>x</b>»")).toEqual([{ text: "<b>x</b>", mark: true }]);
  });
});

describe("snippetPlain (TCK-0095)", () => {
  it("strips the markers, keeps everything else", () => {
    expect(snippetPlain("title: «Import» drops…")).toBe("title: Import drops…");
    expect(snippetPlain("a » b")).toBe("a » b");
  });
});
