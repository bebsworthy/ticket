## As built

- `asset versions` is a plain read: no lock and no import pass.
- A rename's row, event and `mirror_state` path land in one transaction. Replace and rename refuse an asset whose file is missing.
- By-name answers 400 for `..`, an encoded separator, a dotfile or a NUL. Invalid UTF-8 (`%ff`) is 422, as on every route.
- A former name that two live assets had goes to the by-name URL without `?v=`: the row does not say who dropped it last.
- Until TCK-8n07, a crash between a rename's file move and its row is not healed by sync.
- Left for TCK-sf0w: panel thumbnails call `assetBytesUrl` directly and carry no `?v=`.
- SPEC 0.9.44, `MD_FMT_VERSION` 20, no schema change.
