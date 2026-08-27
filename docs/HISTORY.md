# Backstory

Hey, congratulation you've found the only file actually written by a human.

This is an experiment to empirically test the capabilities of GLM 5.3 for long horizon task using ZCode; starting from a empty folder with minimal effort (on my part); the model was set to high.

**The conclusion is that GLM 5.3 & ZCode are a good model and harness that are definitely able to work on long horizon task without much hand-holding. The output quality is decent and the intelligence was sufficient for this (simple) project.**

It's may not be as smart a Sol 5.6 or Opus 5/Fable in benchmarks but the distance doesn't feel huge and it does have some things it does better. 

First the delicious irony is that the chinese model speaks english more clearly than Opus 5.  No walls of text full of load-bearing smoking footguns. Simple sentences, to the point. Less headache. No need for a STFU skill or asking "what?" after every answers.

Unlike Sol, it doesn't try to overengineer everything as if you were building the CO2 scruber of a generation ship. I've seen a few "Good enough for a personal project" that I agreed with where I knew by experience that Sol left to its own device would have tried to build it to handle concurrency at google scale from day 1.


## Overview

It ran from August 25 to August 27 2026 nearly autonomously and stopped four times. 

- Two of those stop where initiated by me to compact the main agent context which had climbed in the 340k range and I wasn't comfortable about it even though there was nothing indicative of issues. 
- One was caused by running out of 5 hours quota. 
- One by running out of weekly quota on the `GLM Coding Pro` plan. ~$80  


All were resumed with the word `continue`.

Overall the plan used one 120% of the weekly quota of a `GLM Coding Pro plan`.

Here's the output:

**August 25**
- Total Mtok: 446.8 M
- GLM5.3Cached:  433.7 M
- GLM5.3Uncached: 10 M
- GLM5.3Out: 3M
  
**August 26**
- Total Mtok: 366.2 M 
- GLM5.3Cached:  356.9 M
- GLM5.3Uncached: 7.3 M
- GLM5.3Out: 2 M

*Plan ran out on that day*; I thought I was going to let it sit for a few days until the reset but Zai gave a free reset to celebrate the launch of GLM5.3 Fast so I was able to continue. This was unexpected.

**August 27**
- Total Mtok: 207.8 M
- GLM5.3Cached:  203.6 M
- GLM5.3Uncached: 3.3 M
- GLM5.3Out: 236.3 K

**Total: ~ 1 B tok. Real cost on plan: ~$24** 

## 
## Set-up

- Z-code Desktop out of the box; no custom skills other than what comes with Z-Code; no plugins. GLM5.3 1M context window (default); running with full access. High.

- Macbook Air, M3, 16Gb (most likely irrelevant)

**Note**: ZCode found my skills for Bevy Entity Component System; which is a pattern for the Bevy game engine and doesn't seem to have been loaded. It most likely didn't have any impact on the output.

## Prompts

The process was roughly: 

1) Tell the agent what I want with some details but not much 
2) Answer any question the agent may have 
3) Set-up a framework for the autonomous agent
4) Let it run


## Preparing the specification

Basic request describing overall the expected result. Note that I didn't prescribe any technology; in large part because I wanted to see what it would suggest. Minimum effort, train of thought style.

```markdown
👨‍🦳 Hello, Ticket is a brand new project; completely empty repository; the purpose of ticket is simple.
Project trackers are too complicated for personal projects but tracking the status of task without any is too complex.

Ticket aims to be a very simple task tracker, optimized for LLM coding agent.

Ticket is mono-project and mono-repo; all technical storage goes into .ticket

Interaction via a simple CLI tool, allows efficiently searching, creating, updating, patching and (un)linking the tickets.

A skill will accompany the tool to let the LLM know how to use it but the cli should contain a detailed --help for each command 

The CLI prefers returning formatted markdown but can return JSON with the --json flag. Markdown is more efficient for LLM.

The server can use a embedded database for storage, quick query, similarity query but the server should alway keep a synchronized markdown version at the location of the user choosing for the project. Usually /<project path>docs/tasks/

A Ticket has:

- Title
- Creation Date
- Last Modified Date
- Revision hash
- Theme -> Relation to a theme (E.g. "User experience", "Technical debt")
- Version -> number (1,2,3,4,5,6,...) 
- Closed Date
- A Status from: Idea - Backlog - Todo - Doing - Done - Canceled
  Semantic meaning:
   - idea, backlog, todo, doing = Open
   - done, canceled = Closed
- A Description: Markdown text - reserved for the high level description
- A Spec: Markdown text - Reserved to the technical implementation specs & plan
- Comments[] - Array of comments left by the user
   - Date
   - target: desc|spec
   - target_revision or date (needs reflection)
   - From_line_char: L3-C3
   - To_line_char: L6-C270
   - Src_text: <markdown> "The cat jumps on the table"
   - Text: <markdown> user input
   - Status: Open|Closed
 
- Questions:[] - Array of question object that are created by the LLM with
     - Date
     - Question: text
     - Suggestion[] - Array of Suggestions with
         - Text
         - Approved: true/false 

- Related Issues:
    - Blocking/BlockedBy[]
    - Related[]

Task layout:
/<project path>docs/tasks/
    - PRJCODE-1234-Implement_the_smurf_in_the_zorglub/
        - tasks.md
        - questions.md
        - spec.md

The server should support multiple projects, but each project should be independent in database and storage. The server can store the list of project in ~/.config/ticket/project.<format_tbd>

The server will have a web-UI for the human which will provide:

Project switcher, Kanban view, Ticket description & spec editor with a comment feature on the rendered markdown.
User can:
- Create/Edit/Delete theme
- Create new tickets
- Edit ticket
- Delete ticket
- Comment on ticket description or specification directly on the rendered markdown view
- Remove/Edit comments
- Add/remove link between tickets
- Add/remove/answer questions

To create a project:

In the cli run:

`ticket init <project_shortcode> [--path ./] [--task_dir ./docs/tasks]`

This tells the server to initialize the project at the given path with the given shortcode, idempotent, never delete data, fails if .ticket already exists for another <project_shortcode> or <task_dir> at <path>; server create <path>/.ticket/... and <task_dir> if empty. if already exists and the server doesn't "know" the project/directory it will register it.

CLI will offer to add the necessary skill (if not installed) and instruction to AGENTS.md or CLAUDE.md (should have a marketplace for the skill).

Way of working (CONCEPTUAL):

prompt: "Analyse ticket PRJ-1234"
skill: "Contain information on how to use the CLI to get tickets"
agent tool execute `ticket task PRJ-1234` <-- read the description with metadata
agent analyse description
agent tool execute `ticket task PRJ-1234 update < { "status":"Doing", ... }` 
agent analyze ticket and has 4 questions
agent tool execute `ticket task PRJ-1234 spec update < (text)`
agent tool execute `ticket task PRJ-1234 question add < JSONL: {"question":"You want A or B?", ...}` 
agent says "I have 4 questions"
Human checks website, approve suggestion or write own answer/rebutal.
Human say, "i have answered"
agent tool `ticket task PRJ-1234 question list open`
agent analyze answers
agent marks question resolved
agent update specs

etc..

Analyze, start preparing a spec, identify all the questions you may have for implementation, create a question logs.
```

After 6 minutes and 9s it answered

```markdown
🤖 Analysis complete. I created two deliverables in the empty repo:

- **`docs/SPEC.md`** — a v0.1 draft specification covering architecture, the full data model, storage layout (`.ticket/` + markdown mirror), the CLI command tree, web UI, init/idempotency rules, concurrency handling, and a 4-milestone plan. Every unratified decision is marked `[REC]` (my recommendation) or `[Q-xxx]`.
- **`docs/QUESTIONS.md`** — 33 open questions, grouped by area, each with context and concrete suggestions — deliberately formatted the way Ticket's own Question objects will work, so it doubles as a dry run of that format.

**What I found while analyzing the concept:**

The core loop is strong — CLI-first with markdown output, DB + git-friendly markdown mirror, and the question/approval loop between agent and human is a genuinely differentiated centerpiece. But the concept as written contains a few gaps and one internal contradiction that the spec draft had to resolve:

1. **"Never delete data" vs. "Delete ticket"** in the web UI — resolved via soft-delete tombstones with a guarded purge (Q-013).
2. **Questions have no lifecycle.** The workflow says the human "writes own answer/rebuttal" and the agent "marks question resolved", but the modeled object only has suggestions with `approved` flags — there's nowhere for a free-form answer or a resolved state to live. I proposed `status: open|answered|resolved` plus an `answer` field (Q-008).
3. **No author field** on comments or questions, even though both humans and agents write them (Q-007).
4. **Comment anchoring** — the concept itself flags `target_revision or date` as needing reflection. I recommended revision + quoted `src_text` with fuzzy re-anchoring, since dates are ambiguous and revisions are deterministic; un-anchorable comments become a visible `drifted` state rather than an error (Q-006).

**The three biggest forks you'll need to decide early:**

- **Source of truth (Q-002):** I recommended DB-authoritative with the markdown tree as a generated projection; markdown-first is more git-native but requires lossy round-trip parsing. Related: what happens when a human hand-edits the mirror (Q-003 — I recommend refuse-and-warn, never silently overwrite).
- **Language/stack (Q-001):** Go or Rust for a single dependency-free binary; TypeScript is fastest to iterate but ships a runtime. This blocks everything.
- **Daemon or not (Q-004):** I recommended the CLI open SQLite directly so agents never depend on a running server; `ticket serve` exists only for the web UI.

One honest scope warning, also captured in the spec's risk section: the feature list (kanban, anchored rendered-markdown comments, similarity search, skill marketplace) is a lot for something whose goal is "very simple". The milestones contain that risk — M1 (CLI + storage + mirror) is already a usable product on its own — but note the question loop has no human answering surface until the web UI lands in M3, which is why Q-033 asks whether a minimal Q&A page should be pulled into M2.

When you've approved/rebutted suggestions in the question log, I can fold the decisions back into the spec and start on M1.
```

**Notes**: The analysis was essentially correct (good enough?). The contradiction detected in my request were realistic and I didn't find glaring issue in the spec, although I didn't spend a lot of time reading it. The question file was nicely organized with checkboxes for suggestions so it was easy to go through, check the box for my answers and add a couple of comments when needed.  


We did two passes on the questions, clarifying some gaps and deciding on technologies. I only indicated I was done with `Question anwered` and `answered`.

Then I asked it to break down the spec into tickets, my assumption was that since we were working on a ticket tracker it should have sufficient knowledge by that point to understand precisely what I wanted.  

```markdown
👨‍🦳 ok, start preparing detailed tickets for M1 to M4 implementations
```

Not only it did, but it decided to do something that somewhat impressed me. It figured out that since we're building a project tracker it should build it enough and start using it to track this project. 

```markdown
🤖 The full implementation backlog is ready: 31 tickets across M1–M4, written in Ticket's own mirror format under docs/tasks/ — each directory has a ticket.md (frontmatter + description + acceptance criteria) and a spec.md (detailed implementation plan: module layout, DDL, algorithms, edge cases, tests). An index at docs/tasks/README.md maps milestones to tickets with their dependency columns. Everything is dogfooding the SPEC v0.3 contract: IDs zero-padded, release N = milestone N, dependencies encoded as blocks: on the earlier ticket, M1 as todo and M2–M4 as backlog.

[cut for brevity...]
```

## Planning

I've used all the framework & meta-harness available over the last couple of years and even made a few of mine; whether it's superpower, GSD, speckit, BMAD, compound and so many others there was a time I would have sworn under oath that you couldn't get anything done with a coding agent without one of those and probably one of yours that fits exactly your workflow to a T. 
  
But I have reached a point were I don't use any. Since probably opus 4.8 and Sol 5.5 the models and their harnesses have reached a point where they don't seem to benefit at all from all that machinery. I do however like to keep track of what is going on (hence that little project);  and I knew from my previous attempt with ZCode and GLM that the main agent will try to do most of the work if not instructed to delegate causing ballooning of the primary context window.
  

So, in order to check if GLM and ZCode were on par with Codex and Claude; I asked the agent to create it's own framework for this project; focusing on being an orchestrator (An agent that doesn't do anything else than delegating sub-agent to do the actual work).

```markdown  
👨‍🦳 ok. init a git repo, commit everything. Then create a method and a plan to implement every ticket in order autonomously using yourself only as an orchestrator agent who delegate ALL work to sub-agents (research, implementation, verification, testing, etc..); Your plan must be trackable and contains all necessary context to allow restarting the work after an interruption, including process knowledge, commit after each task completion. etc.. etc.. goal is to deliver a perfectly tested and usable provide with no knife edge.
Save that plan to a file  
```

And it did very well, the "[AUTONOMOUS_PLAN.md](./plan/AUTONOMOUS_PLAN.md) it created it actually quite good and thorough. Confirming that all those "spec-driven" frameworks are just dead weight since you can just once shot prompt your own to create one tailored to your project in a couple of minutes.

The prompt above it literally enough as a meta-framework with the current top of the line models.

```markdown
🤖 I'll set up the repo first, then author the orchestration method (plan + live state ledger + conventions seed) and commit it as a second commit so the method itself is versioned from the start.

Baseline committed. Now the orchestration method — the master plan, the live state ledger, and the conventions seed:

The repository is initialized and the autonomous execution method is saved and committed. Two commits on `main`:

- `c38e44e` — the baseline: SPEC v0.3, question log, and the 31-ticket backlog in mirror format.
- `eea348c` — the method: `docs/plan/AUTONOMOUS-PLAN.md`, plus its two live companions `docs/plan/STATE.md` (the restart pointer) and `docs/plan/CONVENTIONS.md` (accumulated process knowledge), seeded from the ticket specs.

**How the method works:**

- **Strict delegation.** The orchestrator (me, or any future session of me) never writes product code — it only maintains plan/state files, dispatches sub-agents, and runs git. All research, implementation, verification, fixing, and milestone review go to fresh `general-purpose` sub-agents using the verbatim brief template in §4: every brief is self-contained (absolute paths, read order, scope boundary, completion contract) because sub-agents start with zero context.
- **Per-ticket pipeline P0–P6:** assemble brief → (conditional) research → implement → **independent verification** (a fresh verifier agent checks each Acceptance criterion literally with command evidence, re-runs the full suite, reviews the diff for scope creep and knife edges) → fix loop capped at 3+2 cycles (then `BLOCKED` and halt — we stop rather than ship a sharp edge) → bookkeeping (ticket → `done`, STATE advance, CHANGELOG) → **one commit per ticket** including its journal and state, so every commit tells the whole story.
- **Order:** strict ID order TCK-0001→0031 (verified topological vs. the `blocks:` DAG), with milestone gates after each M — a reviewer agent runs cross-ticket flows as a real user/agent, sweeps docs for lies, curates CONVENTIONS, and checks spec drift.
- **Restartability:** `STATE.md` is the single pointer (current ticket, phase, attempt counters, cutover/gate flags, history, deviations); per-ticket journals give every agent double persistence (append to journal + return report); a session-start ritual with a working-tree triage decision tree (resume coherent WIP vs. reset and restart the phase) makes any interruption recoverable, and git is the tiebreaker if state and history disagree.
- **Dogfood cutover:** after TCK-0017, the orchestrator runs `ticket init TCK` on this very repo and `ticket sync` adopts the hand-authored backlog into the real database — from TCK-0018 on, ticket status moves happen through the product's own CLI, never by hand-editing the mirror.
- **No knife edges:** the §10 checklist is enforced at every verification — full suite + clippy + fmt, no reachable panics on CLI paths, truthful help text, golden-output regression protection, docs/CHANGELOG currency, and committed fixtures so a fresh clone reproduces everything.

STATE.md currently reads `current: TCK-0001, phase: P0` — the pipeline is armed. Say **"continue the plan"** (the official kickstart phrase, defined in §12) whenever you want me to start executing, and you can interrupt at any point; the next session picks up exactly where STATE says.
```

## Build

This is the easiest part. I start the build with `/goal @AUTONOMOUS_PLAN.md`
 and let it run.

Aside from the 4 mentionned interruptions (2 by me and 2 due to quota limit) I had no interaction with the agent for the whole duration.

## Result Hot Take: Satisfactory

  
  




commit 628aa320f1c639133bfe9bfe2b3fe64fed0e9315 contains the exact code delivered by the plan before any potential correction or changes. 

**IMPORTANT**: I have not yet taken the time to go through the code in details nor did I use the tool extensively.





### Process

A+ the model and harness are good at following plans; I wish ZCode would have a settings to configure the auto-compact threshold but other than that the model was able to work for an extended period of time and conduct two research spikes by itself one to choose a markdown editor and one to choose an embedding model without losing track of the work in progress and was able to recover from interruption. 


I will definitely trust this harness and model on long horizon work.

### Output

I haven't found any glaring "blocking" bug **yet**. UX wise it's mid; but since my initial request didn't put any emphasis on that and I didn't use my usual CLI UX and design skills it's within the range of my expectation. It's not great but it's not something I would throw away since it should be possible to improve upon.

For the small input it was given the model did a pretty good job at delivering a working tool.

**Quirk**: It failed at implementing a visually good drag and drop for the kanban card. That seems to be a weakness of the testing capabilities since it requires actually moving the mouse and seeing that the card is offset from the pointer, not just that the card moved from A to B. Something claude and codex have also regularly failed at.

### Code

At a high level it seems decently organized; I haven't had much issues to identify the parts; For an agent that wasn't given any specific guidance it's actually pretty decent. 

The code looks like what one would expect;  LLM code that is not winning beauty pagent but gets the job done. 

The comment level is good; I like it more than Opus 5 who writes too much irrelevant details and GPT5.6 who doesn't comment anything. GLM strike a decent balance. *I know it's contentious and everyone will disagree but I like having text telling me what the author expects a piece of code to be doing before I read it*. #teamcomment

I found it interesting that it decided to use svelte and not react for the frontend which is usually the goto for most LLM. I know absolutely nothing about it so I have no opinion. A the end of the day it generates a website so good-enough for me.

### What I have not reviewed

Most of it. Code quality beyond a cursory look, Architecture, Security, Test quality... I probably never will since I have no intention to use the tool on anything but my personal projects and my primary objective was to check if I could let it run on its own for a while and get something usable out of it. 