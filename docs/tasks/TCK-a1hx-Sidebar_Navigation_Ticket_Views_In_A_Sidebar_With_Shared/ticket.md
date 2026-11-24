---
id: TCK-a1hx

title: 'Sidebar navigation — ticket views in a sidebar, with shared filters'

status: done
closed: 2026-11-24T04:53:19Z
status_changed: 2026-11-24T04:53:19Z

theme: web-ui

release:

created: 2026-11-23T18:13:14Z

blocks: []

related: [TCK-6bqf, TCK-9trw, TCK-p3gf, TCK-q1fd, TCK-r08t, TCK-y734]

parent:

rank:
---

# Description

## Problem

The top bar mixes three kinds of things: ways to look at tickets (Board, History, Plan), an inbox (Questions) and project setup (Themes). List is a fourth way to look at tickets, hidden in a toggle inside Board.

- **Filters get lost.** Board and History share the text, theme, release and parent filters and their URL parameters, but the tabs link to bare URLs, so switching drops them. Plan has no filters.
- **Board/List is not in the URL.** It lives in localStorage, so a List view can't be linked.
- **"Board" is always the way back.** A ticket opened from Plan or History highlights Board, and Esc goes to the board.
- **Clicking a ticket differs.** Board, List and History can open the peek drawer; Plan leaves the page.

## Wanted

A collapsible sidebar replaces the top bar. Agreed design: [Sidebar navigation mockup (project menu, Board, Timeline, folded Questions; sample data) — agreed 2026-11-23](assets/sidebar-navigation.html)

- **Project menu.** The logo and the project code are one button. Its menu lists the projects with open tickets and questions to decide, then All questions. The logo no longer goes to the homepage (reverses that part of TCK-r08t).
- **New ticket and Search** under it.
- **Questions** first, with its count.
- **Tickets** group: Board, List, Timeline, Plan. Timeline is today's History, renamed.
- **Themes, help and the color theme** at the bottom.
- **One filter row** above the content, shared by the four views and kept when switching. Only the view's own options, on the right, change. The header and the "LEG board" title row go away.
- **Timeline:** status, range and zoom stay in the row. Active/closed, sort, grouping, forecast and the legend move into a Display menu; the summary stays as a thin line above the chart (q-5p331y0).
- **Plan:** filters hide the tickets that don't match; a stream with none left disappears. Progress and order still count the whole plan (q-4hf271d).
- **Folds to icons**, by default on narrower windows, then remembered. The question count and the project code stay visible.
- **Every view has a URL.** The project's bare URL opens the last view used.
- **A ticket page keeps the view it came from highlighted**, and Esc goes back there with its filters.
- **Switching projects keeps the view and drops the filters** (themes and releases differ).
- **On a phone** the sidebar is a slide-in panel.

## Out of scope

Listing every project in the sidebar; saved filters; the activity feed (TCK-9trw); the ready queue (TCK-p3gf).
