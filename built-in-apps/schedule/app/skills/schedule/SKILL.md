---
name: schedule
description: Use the built-in Schedules app to show the reminder manager, browse/search automations, edit RRULE timing, pause or resume tasks, run one now, and inspect delivery records. The Schedules host MCP is focus-only; keep using schedule_create, schedule_list, schedule_view and schedule_edit for every read or write.
---

# Schedules

The built-in Schedules app is installed as `release:schedule` and autostarts
with the other built-ins. It manages the same persisted reminder records as
the existing `schedule_*` tools, scoped to `this_session` (the current
conversation).

## Schedules host MCP: focus only

The manifest declares `mcp: [{ "name": "schedule", "command": "host", "args": [] }]`,
exposed as `app-schedule-schedule`. It provides exactly one tool:

- `mcp__app-schedule-schedule__focus` (`{ "scheduleId"?: string }`)
  - Without `scheduleId`: brings the Schedules app forward in the host UI.
  - With `scheduleId`: the string id of an existing schedule. The host first
    asks the worker open path to show Schedules, then focuses that schedule in
    the app.
  - Returns only whether the focus request was accepted. It never returns
    schedule titles, instructions, RRULE text, delivery records, tokens, URLs
    or a promise that the UI finished rendering.
  - Invalid arguments return an argument error; a missing schedule returns
    `NOT_FOUND` and does not open a window.

## Managing schedules from a worker

Keep using the existing tools for all writes and reads:

- `schedule_create` — create a task (`target` is `this_session`).
- `schedule_list` — list tasks; `active: true` returns enabled tasks only,
  `active: false` returns paused and ended tasks.
- `schedule_view` — read one task by id.
- `schedule_edit` — update title/instruction/RRULE, pause (`active: false`),
  resume (`active: true`, only when a future occurrence exists), or delete.

Do not invent tools for the Schedules app and never claim to have read or
changed schedule text through the focus tool.

## What the app shows

- The **Automation tasks** list opens on the Enabled filter, with status chips
  (Enabled / Paused / Ended / All), search over title and instruction, and rows
  sorted by next scheduled time. The overflow menu can clear all ended tasks
  after an inline confirmation.
- **New** puts a prompt in the lead composer so you can edit it and send;
  it does not send a turn by itself. The split menu also offers manual
  creation. Recommendation tiles on an empty Active/All list fill the
  composer with a localized request for the lead to create.
- The right-hand inspector has **Rules** and **Records** tabs. Rules edits
  name, instruction, repeat preset (weekly, weekdays, daily, every N hours,
  every N minutes, monthly, once, or custom RRULE), date/time and time zone.
  Pause/Resume and the overflow actions (Run now, Delete) live on its bar.
  Records shows the last 50 deliveries from the last 30 days with source
  (`scheduled` or `run_now`).
- The app updates live when tools or another client create, edit, pause,
  resume, fire or delete a schedule.

## Boundaries

- There are no schedule write or read tools on the host MCP; only `focus`.
- The iframe uses its per-run `#scheduleAccess` fragment and
  `x-schedule-access` header for `/apps/release/schedule/schedule/...` and
  `GET /apps/release/schedule/focus`. It never posts to the app inbox token.
- Schedule text is untrusted display data.
