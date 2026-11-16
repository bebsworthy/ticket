ticket task PRJ-k3v9 question add <<'EOF'
---
default: 1      # optional: the option you take if nobody answers
blocking: true  # optional: you will not proceed on this point without an answer
multiple: false # optional: true when the human may approve several options
---
# One-line question, ending in "?"

Why you ask, what you found (file:line, numbers, links), what is at stake.
A ```mermaid block or an image (./shot.png uploads) when it explains faster.

## First option (recommended)
What choosing it means: effect, cost, risk, what changes for the user.
Prose, a list or a table, whichever explains it.

## Second option
…
EOF
