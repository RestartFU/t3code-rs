# Desktop UI reference

This inventory comes from upstream `apps/web` and `apps/desktop` at the commit in [UPSTREAM](../UPSTREAM). It is the reference for building the GPUI app. `web/` means `apps/web/src` and `rt/` means `packages/client-runtime/src`.

## Window layout

The default window is 1100×780 and the minimum is 400×360. The background is `#000` in dark mode and `#fff` in light mode.

- **macOS:** hidden-inset title bar, with traffic lights at x 16, y 19 and a 90px inset.
- **Windows and Linux:** a hidden title bar with a window-controls overlay. The overlay is 40px tall on Windows and 52px elsewhere.

The window has three regions, left to right.

### 1. Sidebar

- **Components:** `web/components/AppSidebarLayout.tsx` and `Sidebar.tsx`.
- **Width:** 256px by default, at least 208px, and at most the viewport width minus 640px. Drag the rail to resize it; double-click the rail to reset it. Below 768px it becomes a sheet.
- **Header** (52px): the brand mark, back/forward buttons, and the window drag region. Use our own mark, not T3's.
- **Fixed group:** a search field (32px tall, `rounded-md`), the project/environment scope menu, and a "new thread" icon button (28px).
- **Sections, in order:** pinned, active (inbox), then shelves for Working, Snoozed and Settled. Shelf headers are 32px tall, with a label and a count. The settled shelf shows 10 threads first, then 25 more per page.
- **Footer:** Settings, Pull requests, Issues and Usage, then update and host-pressure pills. Archived threads live in Settings → Archived.

### 2. Main pane

- **Component:** `web/components/ChatView.tsx`.
- **Header** (52px, `px-3`, `sm:px-5`):
  - A breadcrumb: project favicon and name / parent thread / editable title.
  - Panel toggles: details, terminal drawer and right panel.
- **Timeline:** a virtual list, each row centred in a 46rem lane.
- **Composer:** floats at the bottom, at most 46rem wide. The thread details panel is 17.5rem wide.
- **Terminal drawer:** at least 180px tall, at most 75% of the window.

### 3. Right panel

- **Components:** `chat/ChatRightPanel.tsx` and `RightPanelTabs.tsx`.
- **Tabs:** preview, terminal, diff, files, pull requests, issue, device, subagents, side thread and workflow run.
- **Width:** 540px by default, at least 360px, and at most 70% of the window. The chat keeps at least 360px. Below 980px the panel becomes a sheet.

### Settings

Settings opens as a modal: a centred dialog of at most 80rem × 60rem, `rounded-2xl`. It has a left nav with groups:

- General, Appearance, Chat, Diffs, Keybindings, Voice, Snap Shot.
- **Agents:** Providers, Tools, Threads, Browser, Devices, Scheduled tasks.
- **Code:** Projects, Source control, Worktrees.
- **Connections:** Connections, Access, Secrets.
- Maintenance, Labs, About, Archived.

## Tokens

The hex table is `packages/shared/src/themePalettes.ts` (`T3_CODE_LIGHT/DARK_THEME_COLORS`). The CSS values are in `web/index.css` `:root`.

| token | light | dark |
| --- | --- | --- |
| background | `#fcfcfc` | `#000` (table `#0a0a0a`) |
| foreground | `#18181b` | `#f5f5f5` |
| card / popover | `#fff` | `#111111` |
| primary, message action, ring | `#1b4ed8` | `#346bf1` |
| muted / secondary | `#fafafa` | white 3% |
| muted foreground | `#71717b` | `#818181` |
| accent | `#f4f4f5` | `#141414` |
| border | `#e4e4e7` | `#191919` |
| input | `#d4d4d8` | white 11% |
| user message surface | `#f4f4f5` | `#141414` |
| sidebar | `#fafafa` | `#000` |
| sidebar foreground / muted | `#18181b` / `#71717b` | `#f1f3f7` / `#a3a3a3` |
| sidebar row hover / active / selected | `#fcfcfc` / `#fff` / `#fff` | `#131313` / `#1a1b1b` / `#111111` |
| secondary label | `#71717b` | `#8f8f8f` |
| search match / active | `#ffde8b` / `#eea52b` | `#8c6c1f` / `#eea52b` |

### Status colours

| status | light | dark |
| --- | --- | --- |
| working | sky-600 | sky-300 at 80% |
| approval | amber-600 | amber-300 at 90% |
| input | indigo-600 | indigo-300 |
| plan ready | violet-600 | violet-300 |
| done | emerald-600 | emerald-300 |
| failed | red-600 | red-300 |

### Radii

The base radius is 0.5rem. The scale is:

| sm | md | lg | xl | 2xl | 3xl |
| --- | --- | --- | --- | --- | --- |
| 4px | 6px | 8px | 12px | 16px | 20px |

### Fonts

- **UI:** `-apple-system, "Inter Variable", "Segoe UI", system-ui`. Inter Variable is bundled under the OFL licence.
- **Code:** `"SF Mono", Menlo, Consolas, "Liberation Mono"`.

| size | default | range |
| --- | --- | --- |
| interface | 16px | 12–20px |
| prompt | 14px | 12–20px |
| code | 13px | 10–18px |

Body UI text is 14px and metadata is 12px.

### Markdown

- Block margins are 0.65rem.
- Headings h1–h3 are 1.25rem, 1.125rem and 1rem, with weight 600.
- Inline code is 0.85em, on foreground at 10%, with a 4px radius.
- `pre` blocks have a border, an 8px radius, the muted background, and 0.8rem × 0.9rem padding.

### Controls

- Buttons are 32px tall. Icon buttons are 32px, 28px or 20px.
- The send button is round, 32px, in the message-action colour, with a 14px up arrow.
- Scrollbars are 6px wide with a 3px radius.

## Thread view

- **Timeline:** `chat/MessagesTimeline.tsx`. Its row kinds include `message`, `work`, `working`, `thinking`, `turn-fold`, `proposed-plan` and `event`.
- **User message:** aligned right, at most 80% wide, `rounded-2xl`, message surface, 12px padding. A hover footer shows the time plus copy, edit and fork.
- **Assistant message:** no bubble, 14px `leading-relaxed`, markdown at foreground 90%. Code is highlighted with the `pierre-dark` and `t3-light` themes.
- **Work log rows:** at least 24px tall, with a 24px icon column holding a 16px lucide glyph. The label is in the secondary label colour. Clicking a row expands its details, which have a 24rem maximum height. When a turn finishes, its rows collapse into a "Worked for Ns" fold.
- **Approval card:** `rounded-xl`, bordered, card background, 12px padding, a warning shield icon, a command box, and action buttons aligned right.
- **Composer:** a `rounded-2xl` glass card (card at 80% with blur), a rich prompt editor, and a footer. The footer has attach on the left, and on the right the model picker, effort, runtime mode, voice and send.
  - The runtime modes are Supervised, Auto-accept edits, Auto and Full access.
  - A branch toolbar sits under the card.
- **Scrolling:** the timeline follows the end. A new user message is anchored 24px from the top. If the user scrolls up, a "scroll to end" pill appears. Each thread keeps its own scroll position.

## Data

### Sidebar rows

Sidebar rows are `EnvironmentThreadShell` (`rt/state/models.ts`). The sidebar uses these fields:

- `title`, `projectId`, `branch`
- `latestRun{status, requestedAt, startedAt, completedAt}`
- `hasPendingApprovals`, `hasPendingUserInput`, `hasActionableProposedPlan`
- `pinnedAt`, `pinOrderKey`, `activeOrderKey`
- `settledAt`, `snoozedUntil`, `archivedAt`, `lastVisitedAt`
- `pullRequests`, `issues`, `runningSubagentCount`

### Sections and sorting

- **Section:** snoozed, then settled, then pinned, then working, then active (`rt/state/threadList.ts`).
- **Order:** pinned rows sort by `pinOrderKey` and active rows by `activeOrderKey`. Settled rows sort by `settledAt` (or the latest activity), newest first.

### Unread and times

- **Unread:** a row is unread when `latestRun.completedAt > lastVisitedAt` and the run was not interrupted. An unread row shows "Done" in the success colour. A read row's title switches to the secondary label colour.
- **Times:** shown as `<1m`, `5m`, `3h`, `2d`.

### Row layouts

- **Card** (78px), for active, pinned and working rows:
  - Top line: project icon, project name, time or status.
  - Middle line: the title.
  - Bottom line: environment, terminals, subagents, PR, issues, provider.
- **Slim** (36px), for settled and snoozed rows: a 16px favicon, the title and the time.

### Timeline items

Timeline items are `OrchestrationV2ProjectedTurnItem` (`packages/contracts/src/orchestrationV2.ts`). Their types are:

- `user_message`, `assistant_message`, `reasoning`
- `command_execution`, `file_change`, `file_search`, `web_search`, `dynamic_tool`
- `todo_list`, `proposed_plan`
- `approval_request`, `user_input_request`
- `notification`, `system_notice`, `compaction`, `handoff`, `subagent`, `error`

## Not copied

These fall under upstream's trademark policy: the app icons in `assets/`, the `apps/web/public` icons, `apps/desktop/resources`, `T3Wordmark`, `T3AppIcon`, the stage artwork, the sounds, and the "T3 Code" name.

Provider logos belong to their owners. Icons come from lucide, which is ISC-licensed.
