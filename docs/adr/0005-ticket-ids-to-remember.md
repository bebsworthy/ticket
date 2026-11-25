# ADR 0005: Ticket ids that are easier to remember

- **Status:** accepted 2026-11-24 (q-hs27jn6, option 2): the recommendation below, **and
  letters-only ids for new tickets** now, without waiting for the self-test (§4 item 4).
  Implementation: TCK-22s1 (skill text), TCK-rzaz (partial ids for reads), TCK-xm9z
  (letters-only ids). TCK-9hkw, TCK-xm9z and TCK-22s1 are done. §1 to §3 and §5 are kept as written before the decision.
- **Date:** 2026-11-24 (facts checked on `main` @ `d8ea2c0`)
- **Ticket:** TCK-f8z6. Follows TCK-0128 (hash ids), TCK-jvaf, TCK-ag4w, TCK-kzns. Depends
  on TCK-9hkw (partial-id search, backlog).

## 1. Context

Ids like `TCK-w9zq` replaced `TCK-0099` so that clones and branches never hand out the same
id without coordination. The human finds them harder to remember, say, type and spot.

**What we do not have:** any user data. There is one report (the ticket) and no log of
failed look-ups. Everything below about memory is judgement; the code facts and the numbers
are checked. Appendix A is a test to get a first data point.

**Constraints.** Creation stays merge-safe without coordination. Ids are a frozen contract
(SPEC §4.1, goldens). Legacy aliases keep resolving.

## 2. The ticket's questions

**Why is `w9zq` harder?** Measured on the 265 ids of this project:

| Candidate cause | What the ids show | Judgement |
|---|---|---|
| Letters and digits alternate | 213 of 265 mix both; 108 switch class twice or more | likely main cause |
| Not pronounceable | 197 have no `a` or `e`; the alphabet has no `i`, `o`, `u` | likely main cause |
| No order or size cue | random by design | real, and the price of merge safety |
| No locality | same | real; a date or title gives it back |
| Look-alike letters | 215 contain one of `v w 9 q g 5 s 2 z 8 b` | slows reading; folding those pairs makes no two live ids equal, so no mix-up today |

A one-character slip is rarely another ticket: a random one hits a live id with chance 0.03
% (265 tickets). With sequential numbers it nearly always did. The random form fails loudly,
which is a point in its favour.

**Which tasks hurt?** Judgement, with what already helps:

| Task | Shipped | Still open |
|---|---|---|
| Type an id into ⌘K | TCK-jvaf: exact id, this project | no code, partial, pasted text: TCK-9hkw |
| Type an id in the CLI | any letter case | must be whole and exact |
| Find it by words | `ticket search`, palette, board filter (title, id fragment) | – |
| Read an id in a text | TCK-ag4w chips: status dot, title on hover, click | – |
| Read an id in a Claude Code reply | TCK-kzns: link, title box | other harnesses; an agent that writes only the id |
| Say an id to an agent, recall it later | – | **the remaining gap** |
| "The one I just made" | `task new` prints it | recall only |

So most of the hurt is *copying and finding*, and that is shipped or planned. What is left
is *recalling and saying*.

## 3. Options

Capacity rule today: suffix length grows so that `n²/(2S) ≤ 0.25` (`ID_BIRTHDAY_BUDGET`; `S`
= number of possible suffixes). It is cautious: a draw is checked against every local
ticket, so only tickets made in separate clones before they merge can clash (linked
worktrees share one database by default). A clash is a reported conflict, never silent. "Two
clones" below = chance that two clones that each made 50 tickets clash; "all blind" = chance
of any clash if 265 tickets were drawn with no checks. A 4,000-run simulation with the local
check gave 0.33 % today, 1.0 % for 4 letters, 3.5 % for one proquint.

| Suffix form | Bits | Fits rule up to | All blind, 265 | Two clones, 50 each |
|---|---|---|---|---|
| **Today**, 4 of 32 | 20.0 | 724 | 3.3 % | 0.24 % |
| Letters only, 4 of 22 | 17.8 | 342 | 14 % | 1.1 % |
| Letters only, 5 of 22 | 22.3 | 1,605 | 0.7 % | 0.05 % |
| Syllables, 5 letters (`lusab`, one proquint) | 16.0 | **181** (below 265) | 41 % | 3.7 % |
| Syllables, 7 letters (`jagosib`) | 22.0 | 1,448 | 0.8 % | 0.06 % |
| Word pair, 1,024 × 1,024 words | 20.0 | 724 | 3.3 % | 0.24 % |
| 4 digits / 6 digits, random | 13.3 / 19.9 | 70 / 707 | 97 % / 3.4 % | 22 % / 0.25 % |

**3.1 Pronounceable.** `TCK-lusab` is too small: 16 bits is already used up. Seven letters
match today's safety, but `i o u l` are in no parser: `ids.rs`, `paletteJump.ts`,
`mods/ticket-links` and `e2e-loop.sh` change, and older binaries ignore the directories. A
word pair cannot use `-` (`ids::split` cuts at the last, `dir_id` at the first), so it must
be glued (`braveotter`) and needs a permanent word list.

**3.2 Alphabet.** *Digits only* is out: that is the legacy shape, reserved so 144 aliases
can never be shadowed. *Letters only, new ids only* is cheap: the 22 letters already pass
`is_hash_suffix`, so parsers and older binaries accept `TCK-mapks`; the generator,
`suffix_len`, SPEC §4.1 and tests change, nothing migrates. But it goes to 5 letters after
ticket 342 (265 now); today's form does after 724. Dropping look-alikes costs bits and
prevents no mix-up we have (§2).

**3.3 Local `#99`.** `num` is per database. Here it equals the legacy number for all 144
migrated tickets, but a fresh clone adopts directories in name order, so `#99` is another
ticket there. A bare `99` already means the legacy id in the palette and the board filter.
Merge-safe only if it is never written down.

**3.4 Title handles.** 32 of 34 open tickets (220 of all 265) have a title word no other in
that set has. `ticket search` and ⌘K already find by title. As an argument (`ticket task
wizard`) it is unsafe for writes: a new ticket can change what it names.

**3.5 Partial ids** (from TCK-9hkw). Two characters single out all 34 open tickets, three
single out 261 of 265, and about 98 % at 724 (computed). In the CLI, `resolve_ticket_id`
runs first in every core, writes included, so partials must be for **reads only**: exact
match first, several matches listed and refused, at least 3 characters with a letter (digits
stay legacy), never saved.

**3.6 Recency (`@last`).** Possible (the creator is `status_history[0].actor`; `@last` is
just NotFound today) and merge-safe if never stored. But with several agents, whose last? A
write on the wrong ticket is the failure, and `task new` already prints the id.

**3.7 Display aids.** Colour or glyph: no migration, unproven. *Title next to the id,
everywhere* is the form that also works in agents' messages.

| Option | Merge-safe | Contract | Migration cost | Verdict |
|---|---|---|---|---|
| 7-letter syllables | yes | id shape breaks | new ids only: parsers; old binaries fail | no, unless the test is clear |
| Word pair | yes | id shape breaks | as above + word list | no |
| Letters only, new ids | yes | generator + SPEC | none, forms mix forever | **later, if the test says so** |
| Digits only | yes at 6 | collides with legacy shape | not possible as is | no |
| `#num` handle | only if never shared | display | none | no |
| Title argument | yes (read) | display | none | no; search has it |
| Partial id, reads | yes | CLI help, goldens, SPEC | none | **yes** |
| `@last` | yes | CLI help, goldens, SPEC | none | not now |
| Id + title everywhere | yes | skill text | none | **yes** |

**Re-keying old ids is out for every form.** TCK-0128 was 148 files (+9,253/−3,176) and its
converter is deleted (TCK-47ms). Since then `discussion.jsonl` lines are frozen: 22 of 277
events name a hash id. `ticket_aliases` allows one alias per ticket (144 have one), and
`was:` takes only a legacy id. 178 mentions are in commit messages, 3,491 in tracked files.
Any new form is for **new tickets only**.

## 4. Recommendation

Keep the encoding. Make the id something you rarely have to recall.

1. **Do TCK-9hkw** (⌘K: partial ids, pasted text, other projects). Its spec is a starting
   point, not a design; the biggest gain.
2. **Agents write id + title** at first mention (`TCK-w9zq Hash ticket ids`). Skill text
   only; today's skill has no such rule.
3. **CLI partial ids for reads** (§3.5). Frozen contract, so it needs an explicit yes; a
   separate ticket, after 1.
4. **Run Appendix A once.** If letters-only wins clearly and the human wants it, file the
   generator-only change (§3.2) before about ticket 342.

## 5. Consequences and open points

- Ids still look random; recalling one after a break stays hard. This proposal makes that
  rare, not easy.
- Question, comment and asset ids (`q-…`, 7 characters, same alphabet) are harder still and
  not covered; TCK-9hkw finds questions too.
- What would change this: a self-test showing a large recall gap.

## Appendix A: self-test (about 5 minutes of work round a 10-minute break)

Made-up ids, drawn once at random. 3 items per form is tiny, and it tests one person: a
hint, not proof. Reading this sheet counts as studying it.

1. Study for 3 minutes. Say each id aloud twice.
2. Work on something else for 10 minutes.
3. Cover the table. From each title, write the id. 2 minutes, no hints.
4. Score (below). Repeat another day with new ids if it matters.

| Title | Form | Id | | Title | Form | Id |
|---|---|---|---|---|---|---|
| Export to CSV | A | `TCK-0ae0` | | Dark theme | D | `TCK-eager-island` |
| Login timeout | B | `TCK-fwqvc` | | Rate limit | E | `TCK-089580` |
| Slow start | C | `TCK-jagosib` | | Backup job | A | `TCK-527t` |
| Print layout | D | `TCK-calm-quarry` | | Menu icons | B | `TCK-jbctk` |
| Cache size | E | `TCK-046534` | | Undo delete | C | `TCK-bijasaj` |
| Font loading | A | `TCK-hqke` | | Tab order | D | `TCK-tidy-lantern` |
| Audit log | B | `TCK-vrmbx` | | Zoom level | E | `TCK-843756` |
| Email footer | C | `TCK-zokomuh` | | | | |

Forms: A today · B 5 letters · C syllables · D word pair (easier than a real 1,024-word
list; hyphen for reading only) · E 6 digits. Score each form: right (of 3), off by one
character, would type it.

**Recall sheet** (hide everything above): Zoom level ____ · Undo delete ____ · Audit log ____ ·
Font loading ____ · Dark theme ____ · Export to CSV ____ · Slow start ____ · Rate limit ____ ·
Menu icons ____ · Print layout ____ · Email footer ____ · Backup job ____ · Cache size ____ ·
Login timeout ____ · Tab order ____
