<script lang="ts">
  // Questions inbox route (/:code/q, TCK-0027): one project's questions in
  // the shared inbox (components/QuestionsInbox.svelte).
  import { untrack } from "svelte";
  import { questionsInbox } from "../api/questions.ts";
  import QuestionsInbox from "../components/QuestionsInbox.svelte";
  import type { ProjectFeed } from "../events/feed.svelte.ts";
  import { projectKey, trackMounted, useQuery } from "../state/queries.svelte.ts";
  import type { QuestionInboxData } from "../api/types.ts";

  let { code, feed }: { code: string; feed: ProjectFeed } = $props();

  const projectCode = untrack(() => code);
  const inbox = useQuery<QuestionInboxData>(
    projectKey(projectCode, "/api/questions?status=open&status=answered"),
    () => questionsInbox(projectCode, ["open", "answered"]),
  );

  $effect(() => {
    trackMounted(inbox, true);
    return () => trackMounted(inbox, false);
  });

  const data = $derived(inbox.data?.rows.map((row) => ({ ...row, project: projectCode })));
</script>

<QuestionsInbox code={projectCode} {data} error={inbox.error as Error | undefined} {feed} />
