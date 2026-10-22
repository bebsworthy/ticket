// The active project context: `request` injects it as `X-Ticket-Project`
// on every call (TCK-0020 "Project selection"; the server defaults to its
// primary when the header is absent — the SPA always sends the route's
// project so deep links work against any registered project).
//
// DERIVED FROM THE ACTIVE ROUTE, SYNCHRONOUSLY (TCK-0027's Run 2 finding
// 2): the first App render's setup-time fetches (the nav badge, a
// cold-loaded route's queries) fire during component init — BEFORE any
// $effect could publish a module variable — so on a cold load of
// /EMP/q they reached the server header-less and rendered the PRIMARY
// project's data. The router's route is module-initial state (parsed
// from location.pathname at import, before anything fetches) and moves
// synchronously on navigation, so reading it AT REQUEST TIME resolves
// the project with no setup/effect ordering involved at all.

import { router } from "../lib/router.svelte.ts";

/** The route's project code (null on root — the picker's route — and on
 * a notfound path with no shortcode-shaped first segment; requests then
 * omit the header and the server answers with its primary). TCK-0100: a
 * notfound path under a project (`/TCK/nowhere`) keeps that project's
 * context, because the 404 renders inside its shell (switcher + badge). */
export function getActiveProject(): string | null {
  const route = router.route;
  return route.name === "root" ? null : route.code;
}
