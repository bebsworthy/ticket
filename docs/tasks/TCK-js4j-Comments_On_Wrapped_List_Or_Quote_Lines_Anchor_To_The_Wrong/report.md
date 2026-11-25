## Result
Ticket texts map a selection to the source as documents do. Leaves with a wrong character in this project's texts: 1,100 before, 0 after.

## Decisions
### Multi-line code in a list, in a quote or indented renders differently
It had no leaf: the next text stood in it, its own lines were lost, and all text after it was one piece off. It now shows its lines. 8 of 1,258 texts here render differently, the rest are byte-identical. Undo cost: low. Source: my call

### Comments stored with a shifted span
Not rewritten: their mark now sits on the text they stored. No comment of this project moves. Undo cost: none. Source: ticket

## Left out
A footnote definition in the middle of a ticket text still shifts the text after it; named entities outside the small table shift the rest of their leaf.

## Checked
`just check`, embeddings leg, e2e, e2e-release.
