sync audit · TCK
  imported: 1  docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/dropped.txt
  renamed:  1  docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/moved.txt → renamed.txt
  conflict: 1  docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/big.png · a git-lfs pointer, not the asset's bytes — run git lfs pull (neither --keep-file nor --keep-db applies)
      resolve: ticket sync --keep-file docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/big.png
            or ticket sync --keep-db  TCK-gcmr:assets/big.png
  conflict: 2  docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/gone.txt · asset file is missing (row a-gwzdb1b records it, sha 283bb9de) — restore it from git (git checkout -- docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/gone.txt; git log --all -- docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/gone.txt finds its bytes), or accept the deletion with ticket sync --keep-file or `ticket task TCK-gcmr asset remove a-gwzdb1b`
      resolve: ticket sync --keep-file docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/gone.txt
            or ticket sync --keep-db  TCK-gcmr:assets/gone.txt
  conflict: 3  docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/marked.txt · git conflict markers in a text asset — take one side (git checkout --ours -- docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/marked.txt, or --theirs) or edit it; ticket sync --keep-file imports it as it is
      resolve: ticket sync --keep-file docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/marked.txt
            or ticket sync --keep-db  TCK-gcmr:assets/marked.txt
  conflict: 4  docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/removed.txt · asset was removed but its file is still on disk with bytes this clone did not remove — resolve with ticket sync --keep-file (re-register the new bytes) or --keep-db (keep it removed; the file is archived)
      resolve: ticket sync --keep-file docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/removed.txt
            or ticket sync --keep-db  TCK-gcmr:assets/removed.txt
  conflict: 5  docs/tasks/TCK-zxry-Content_Commands_For_Desc_And_Spec/assets/my shot.txt · two live assets hold this name after a merge: a-7k2m9xq (sha 4c55a855) and a-87hs9a6 (sha 3fd30542); the file (sha 3fd30542) is a-87hs9a6's — ticket sync --keep-file removes the others, --keep-db renames them; to keep both, put the other bytes beside it (git show <rev>:'docs/tasks/TCK-zxry-Content_Commands_For_Desc_And_Spec/assets/my shot.txt' > docs/tasks/TCK-zxry-Content_Commands_For_Desc_And_Spec/assets/<name>) and sync again
      resolve: ticket sync --keep-file 'docs/tasks/TCK-zxry-Content_Commands_For_Desc_And_Spec/assets/my shot.txt'
            or ticket sync --keep-db  'TCK-zxry:assets/my shot.txt'
  conflicts: 5 · missing: 0 · extra: 0 · clean: 4

  kept db:  1  docs/tasks/TCK-zxry-Content_Commands_For_Desc_And_Spec/assets/my shot.txt · asset a-7k2m9xq renamed to my shot-2.txt (its bytes: git show <rev>:'docs/tasks/TCK-zxry-Content_Commands_For_Desc_And_Spec/assets/my shot.txt' > 'docs/tasks/TCK-zxry-Content_Commands_For_Desc_And_Spec/assets/my shot-2.txt')
  imported: 1  docs/tasks/TCK-gcmr-Links_Between_Tickets/assets/gone.txt · removed
