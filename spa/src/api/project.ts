// The active project context: `projectApiPath` (api/envelope.ts) puts it
// in every project-scoped API URL, `/api/projects/<CODE>/…` (TCK-nmah; the
// server has no default project, so every call names the route's project
// and deep links work against any registered project).
//
// DERIVED FROM THE ACTIVE ROUTE, SYNCHRONOUSLY (TCK-0027's Run 2 finding
// 2): the first App render's setup-time fetches (the nav badge, a
// cold-loaded route's queries) fire during component init — BEFORE any
// $effect could publish a module variable — so on a cold load of
// /EMP/q they reached the server without a project and rendered the
// PRIMARY project's data (the old header-plus-default design). The router's route is module-initial state (parsed
// from location.pathname at import, before anything fetches) and moves
// synchronously on navigation, so reading it AT REQUEST TIME resolves
// the project with no setup/effect ordering involved at all.

import { router } from "../lib/router.svelte.ts";

/** The route's project code (null on root — the picker's route — on the
 * cross-project inbox (TCK-st5d), and on a notfound path with no
 * shortcode-shaped first segment; a project-scoped request there throws
 * instead of reaching the server projectless). TCK-0100: a notfound path
 * under a project (`/TCK/nowhere`) keeps that project's context, because
 * the 404 renders inside its shell (switcher + badge). */
export function getActiveProject(): string | null {
  const route = router.route;
  return route.name === "root" || route.name === "inbox" ? null : route.code;
}
