// A refetch brings what it brought before in new objects (TCK-thtz). What
// renders a whole document from them would replace it, and with it the
// reader's selection: such a value is read through `steady`.

/** For `$derived.by`: `get`'s value, and while its JSON (a Map's entries)
 * stays the same, the same object. */
export function steady<T>(get: () => T): () => T {
  let last: { json: string; value: T } | null = null;
  return () => {
    const value = get();
    const json = JSON.stringify(value instanceof Map ? [...value] : value);
    if (last?.json !== json) last = { json, value };
    return last.value;
  };
}
