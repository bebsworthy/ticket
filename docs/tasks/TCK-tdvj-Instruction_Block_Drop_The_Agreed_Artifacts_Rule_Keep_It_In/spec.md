The question said "leave the block at v2"; the block is v4 now (TCK-rcvp added the `TICKET_AGENT` sentence, which stays), so this is v5, not a revert.

- `skill/mod.rs`: remove the three lines "When the human agrees … link it from the spec." from `BLOCK_INNER`; `BLOCK_BEGIN` becomes v5. A begin marker of any version is replaced in place.
- `tests/engine/skill.rs` (the pinned block) and SPEC §9 where the block is described, with a version bump. CHANGELOG with the upgrade line (re-run `ticket skill install`).
- Keep SKILL.md's "Agreed artifacts" section, the `brief` assets and the stderr hint.
- Refresh this repo's own AGENTS.md block with `ticket skill install` in the same commit.
- TCK-yca3 reworks the same block: whichever lands second rebases on the other's version.

Done when: `just check` green, a v4 block upgrades to v5 in place (test), q-mpgmzpn resolved.
