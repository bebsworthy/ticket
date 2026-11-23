<script lang="ts">
  // Every project's questions (/q, TCK-st5d) in the shared inbox
  // (components/QuestionsInbox.svelte), from the global `GET /api/questions`.
  // The shell keeps the global feed open while this route is.
  import { allQuestions } from "../api/questions.ts";
  import QuestionsInbox from "../components/QuestionsInbox.svelte";
  import { trackMounted, useQuery } from "../state/queries.svelte.ts";
  import type { GlobalInboxData, GlobalInboxRow } from "../api/types.ts";

  const inbox = useQuery<GlobalInboxData>("/api/questions?status=open&status=answered", () =>
    allQuestions(["open", "answered"]),
  );

  $effect(() => {
    trackMounted(inbox, true);
    return () => trackMounted(inbox, false);
  });

  const projects = $derived(inbox.data?.projects ?? []);

  // A project that stops being readable keeps its rows as last read: a busy
  // database must not take the selected question and a half-typed answer
  // off the screen.
  const lastRead = new Map<string, GlobalInboxRow[]>();
  const data = $derived.by(() => {
    if (inbox.data === undefined) return undefined;
    const { rows } = inbox.data;
    const stale: GlobalInboxRow[] = [];
    for (const { shortcode, error } of projects) {
      if (error === null) lastRead.set(shortcode, rows.filter((row) => row.project === shortcode));
      else stale.push(...(lastRead.get(shortcode) ?? []));
    }
    if (stale.length === 0) return rows;
    return [...rows, ...stale].sort((a, b) => (a.date < b.date ? -1 : a.date > b.date ? 1 : 0));
  });
</script>

<QuestionsInbox code={null} {data} error={inbox.error as Error | undefined} {projects} />
