<script lang="ts">
  // ActorLabel (TCK-rcvp) — one recorded actor: an agent reads "agent ·
  // claude, on behalf of Ada", a human reads as recorded. A box that clips
  // its text prints `actorText` itself.
  import { actorText, parseActor } from "../lib/actor.ts";

  let { actor }: { actor: string | null | undefined } = $props();
</script>

<span data-testid="actor" data-kind={parseActor(actor).kind}>{actorText(actor)}</span>
