# Working together in Puffling: design

**Approved by the owner on 2026-12-13.**

Marks: **(owner)** was decided by the owner on 2026-12-13; **(call)** is the designer's choice, open to correction.

## 1. Intent
Several people work on the same boards and docs, each in their own Puffling. Working alone must stay exactly as it is: instant, offline, no account.

**Goals**
- Two separate profiles: **This computer** and **Cloud** **(owner)**. Boards never mix.
- The cloud profile is as fast as the local one, and goes on working without internet **(owner)**.
- Nothing anyone typed is ever lost without being told.
- The server can move between a rented server, a hosting service and an own computer without changing the app. The app only connects; setup and hosting are the host's side **(owner)**.
- The app stays small.

**Non-goals for the first version**
- Accounts for strangers, payments, storage limits per customer **(owner: just our team first)**.
- Letters appearing one by one, as in Google Docs **(owner: merge by paragraph)**. Cursors do show, see "Who's here".
- Boards limited to some members **(owner: the whole team sees every cloud board)**; view-only people **(owner: owner and members)**.
- End-to-end encryption: whoever runs the server can read the cloud boards. The app says so where you join.
- A phone or web version. Several cloud profiles at once (the design doesn't block it).

**Anti-goals**
- A problem in the cloud touching a board on This computer.
- A click that waits for the internet.
- An older copy of the app erasing what a newer one wrote.

**Settled after a fresh reader's check, all (call):** server restores (§5), page and file identity (§5), notices when your text is replaced (§6), deletes that arrive late (§6), what an AI read (§8), undo of your AI's changes (§6), boards as requests of their own (§5), large pages (§5), edits from outside (§5), cards whose column is gone (§6).

## 2. Approaches

| Approach | Trade-off | Result |
|---|---|---|
| A server that puts everyone's changes in order, and a full copy on each computer | Instant, offline, reuses Puffling's operations; clashes have to be handled | **Chosen** |
| Boards live only on the server | Simplest, but every click waits and nothing works offline | Rejected |
| Computers sync with each other (CRDTs) | Nothing to host, but people must be online together, a second data model, no clear way to remove someone | Rejected |
| A ready-made backend (Supabase, Firebase) | Less to run, but its library goes into the app, our rules are written twice, and moving away is hard | Rejected: the owner wants to change hosts freely |

Server storage **(call)**: one SQLite file. Plain files, as the app uses, can be left half written across several files after a crash, and Linux allows two pages that differ only in capitals, which Windows can't hold. Postgres needs a second program to run, which a team doesn't need.

## 3. What people see
The look of every new screen is settled with mockups in the browser pane before it's built. What was picked is in `2026-12-13-collaboration-mockups/` (`team.html`, and `profiles.html`, where A was picked).

- **Profile switcher** **(owner, from a mockup)**: the boards list is headed by the profile instead of "Boards": a round laptop and "This computer", or a round blue cloud and "Cloud". A click opens the two to pick from, each with who sees it ("Only you", or the team's names). Folded into a strip, the round picture stays. You see one profile's boards at a time. The last one used opens at the start.
- **What marks the cloud**: a blue cloud before the board's name, the people who are here at the top right, and people's pictures on cards. The local profile has none of these and looks as it does today.
- **First time in Cloud:** "Paste your invite", then your name. One line says who can read the boards.
- **Copy to cloud** in a board's menu makes a new cloud board with its cards, archive, pages and files; its history isn't copied and the original stays. **Copy to this computer** does the reverse. A board is never in both.
- **Who's here:** round pictures (first letter on a color) of people who have the board open; one on a card or page someone has open. In a page, also who's typing and where their cursor is, with their name and color **(owner, 2026-12-13)**. From a mockup **(owner)**: a cursor in their color with a flag that has their name; while they type, the flag has three hopping dots, and once they stop it fades and only the cursor stays. Their words arrive a few at a time, when they pause, and shine in their color for a moment. Not stored anywhere.
- **Who did it:** "Sam" or "Sam's AI" on comments, the card's last move and in Activity.
- **State of sending**, a row at the bottom of the boards list, above Team: nothing when all is sent, "3 waiting", or "Offline". A click shows details.
- **Team** (opened by a button above Preferences, only in the cloud) slides in from the right **(owner, from a mockup)**: a list of people with their face, name, and whether they own the team or when they were last here. A click on someone opens what can be done: their computers, a new link, make owner, remove; for yourself your name and color, your computers, leave. "Invite" is at the top; open links, your computers, deleted boards and the server are quiet buttons at the bottom.
- **Messages** (§6) are a button in the three-dot menu at the top right **(owner)**. While some are left, their number is on the three dots, and on that button once the menu is open. Each message has its own buttons and goes away once it's dealt with.
- **Yours alone**, not shared: the order of boards, the board's layout (card size, lanes, rows), filters, theme, sounds, notifications.
- **Assigning** **(owner)**: a cloud card can be given to one or more people. "Who" is a detail in the card window like tags, with round pictures to pick from; the pictures show on the card; Filter has "Mine" and each person. You're told when someone else, or their AI, gives you a card. Someone who leaves is taken off their cards. Local cards don't show it.
- **Reminders** come from both profiles, whichever one is showing; each profile can be switched off. From Cloud, due dates remind you of cards given to you; "all cards" can be chosen instead **(call)**.

## 4. People and access
- One server is one team. One **owner**; everyone else is a **member**. The owner can hand ownership over.
- Members do everything on boards, including creating them and deleting cards, columns and pages. Only the owner invites and removes people, deletes boards and brings deleted ones back **(owner)**. The server checks this; the app only hides the buttons.
- **Invite link** `https://<server>/join/<code>`: made by the owner, works once, for 7 days. You paste it into Puffling. Opened in a browser, the page only explains that.
- **Another computer:** you make a link for yourself in Team; it works once, for a day. If you have no computer left, the owner makes one for you. If the owner has none left, the host runs `puffling-server owner-link`.
- The code is traded for a key that belongs to that computer. Windows Credential Manager keeps it, never a file in the data folder. The server stores only its hash. You can remove your computers one by one; the owner can remove anyone's.
- The first start of a new server prints the owner's invite link.
- **Removed or left:** the server refuses the key at once. The app then keeps unsent changes as a readable file in Documents, says so, and removes its copy of the cloud boards. This happens only on the server's clear answer "removed", which it remembers for good. A key the server doesn't know (another or restored server) removes nothing: the boards stay readable, and the app asks for a new link. A computer that never connects again keeps what it had; the app can't prevent that.

## 5. How changes travel
Every change is already an `Op` with an inverse. The server is the only one that decides their order.

**On each computer** the cloud profile is an ordinary data folder of its own, beside the local one. Each board folder also has:
- `confirmed/`: the board, archive and pages as the server last confirmed them, and the number of the last change in it.
- `pending.jsonl`: own changes the server hasn't confirmed yet.

A local change is applied to the board shown and added to `pending.jsonl` under the same board lock, so it's instant and survives a crash.

**A change** holds: its own random id, the board, the op, the values it replaced (its inverse), the number of the last confirmed change it was based on, the time, and whether a person or their AI made it.

**The server**, one change at a time per board, in one database transaction:
1. Ignores an id it already has, and answers as before (the first answer may have been lost).
2. Stamps the person from the key used, never from the message.
3. Fits the op to the board as it now is (§6).
4. Applies it with the same `apply` as the app, gives it the next number, stores the entry with its new inverse, and sends it to everyone, the sender included. Or refuses it with a reason.

**On receiving** numbered changes, the app applies them to `confirmed/`, drops its own that were confirmed, and makes the shown board again from `confirmed/` plus what's still pending. As everyone applies the same changes in the same order, everyone ends up with the same board.

- Every 100 changes, and on connecting, the server sends a checksum of the board. If it differs, the app fetches the whole board again and puts pending changes on top.
- A gap in the numbers, or an absence longer than the kept history, also fetches the whole board.
- Drags and typing in progress finish first, as with outside changes today.
- A pending change that no longer applies after a rebuild isn't shown, but stays pending until the server answers.

**Pages and files** have an id for life in the cloud, sent with every change that names one; titles and file names stay what people see and what links use. When the server gives a new page or file another name because its name was taken, its answer says so, and the app renames it in its folder, in waiting changes and in the pages that show it before sending those.

**Boards** are made, copied to the cloud, deleted and brought back by requests of their own, not by changes, and these need a connection; the buttons say so when there's none. A copy appears for the team only once it's complete; an interrupted one goes on, or is cleaned up after a day. When a board is deleted, others are told, and their copy goes. Their waiting changes are kept for 30 days and sent if the board comes back.

**After a server was restored from a backup** it has forgotten the newest changes. Apps say the number and id of the last change they have; if the server doesn't have that one, the two have parted. Each app keeps what it sent for 30 days, so it sends its own changes from after the last shared one again, as waiting changes, before it takes over the server's board. Changes the server already has are ignored by their id. The guide says to check the list of people after a restore, as someone removed since is back.

**Size:** the text a page change was based on is sent as a reference when the server still has it. A change can be 20 MB and is sent in pieces. A page can be 5 MB in the cloud; the app says so when it gets longer, and copying says which page is too long.

**Edits from outside the app** (another editor, a file dropped in the folder) aren't taken over in the cloud profile. They're never erased either: before the app writes over a file that isn't as it left it, it moves that one to Documents and says so. The local profile stays as open as it is.

**Connection:** one secure WebSocket for everything, with JSON messages and binary pieces for files, so that the app needs one small library and Windows' own encryption. It tries again after 1 s, doubling up to 1 minute, and at once when Windows says the network is back. Addresses without `https://` are refused, except for this computer itself.

It runs while Puffling is open or in the tray, whichever profile is showing.

## 6. When changes clash
| Case | What happens |
|---|---|
| Different fields of one card | Both count |
| The same field | The one that reaches the server last counts. If it was made without having seen the other, that person is told: "Sam also changed the title of “Fix login”. Yours came later", with **Use Sam's** and **Keep mine** |
| The same description | Merged by paragraph, like pages (below); the card window shows the choice as it does today |
| Tags, people, checklist | Merged item by item against the replaced value: what either person added, removed or ticked counts. Checklist items get an id for this |
| Two moves of one card | The last one counts |
| A card dropped among cards that moved meanwhile | It goes after the same card as when it was dropped; if that one has gone, to the same place by number. The change carries the neighbour's id for this, beside the op |
| A change to a card that was deleted or archived | Refused. "Sam deleted “Fix login”. Your change wasn't saved." with **Bring it back with my change** |
| Something deleted by someone who hadn't seen its newest change by another person | Refused: "Sam changed “Fix login” since. Delete it anyway?" Also for pages, files and Delete forever |
| A card added, moved or brought back to a column that's gone | It goes to the first column, as `apply` does today |
| A column deleted while someone adds a card to it | Refused, as a column with cards can't be deleted |
| Two pages with the same name | The second gets " (2)", ignoring capitals |
| A page renamed while another person writes in it | The writing goes to the renamed page. The server keeps renames for good |
| A page deleted while another person writes in it | The page comes back with what was written |

**Pages** are sent whole, with the text they were based on. The server compares the three versions (based on, mine, now) block by block, with the blocks the editor uses:
- Blocks only one side changed take that side's text. Added, removed and moved blocks work the same way.
- If both changed the same block differently, the server merges the rest, keeps the block as it now is, and answers with the writer's version of that block.
- The writer gets a message with **See both**: a window with the two versions, where a click keeps one, or **Keep both** **(owner: you choose; the window from a mockup)**. The page has a mark in the list until that's done. The unsent version is kept on disk until then.
- The same comparison runs on the open page, so someone else's change to another block appears without moving your caret. Only a change to the block you're typing in waits, and becomes the choice above.
- Unsent saves of the same page are joined into one.

**Undo:** Ctrl+Z takes back your own changes only. Your own AI's changes can be undone from the notice and from Activity, as today. For other people's changes Activity offers **Put back**, which makes the earlier value your own new change. Each is sent as a new change and goes through the same rules, so undoing a page save takes back only your blocks. "It was changed again since" still refuses.

**Refused changes** are never dropped silently: each is a message (§3) with the reason, until it's tried again or closed.

## 7. Files
- Adding a file to a cloud board becomes an op (`AddFile`: name, size, SHA-256). The content is sent in pieces and goes on after a break. The page shows "Uploading…" to you, and "Not here yet" to others until it has arrived.
- The server stores each content once, by its hash, and checks it.
- Files up to 10 MB are fetched in the background, larger ones when you open them. The limit for one file stays 200 MB.
- Own icons of cloud boards travel the same way.
- A removed file can be brought back for 30 days; after that its content is deleted if nothing uses it.

## 8. AI
- AI access is set for each profile. For Cloud it's **off at first**, on each computer, and each person decides for their own AI **(owner)**. Once on, the level starts at "Edit, but never delete", as for local boards.
- The MCP program works on the cloud profile's folder like the app does, and never holds the key. Its changes wait in `pending.jsonl` until Puffling is open or in the tray; the tool's answer says so.
- Owner actions are never available to an AI. `create_board` makes local boards unless told otherwise. Boards say which profile they're in, and a name found in both must be given as an id.
- For cloud boards, reading a page or card gives a version, and the tools that replace a page, description or checklist must name it. If it changed since, the tool refuses and the AI reads again, so an AI can't remove what it never saw. Checklist items are given with their ids.
- A clash with an AI's change is shown to that AI's person, as if it were their own.
- Cards and pages of others can contain text meant to mislead an AI. That's one reason it's off at first, and the switch says so.

## 9. The server
- `puffling-server`: a Rust program in this workspace that shares `kanban-core`. It isn't part of the app's installer. Built for Linux and Windows, and as a container image.
- Everything is in one folder: `puffling.db`, `files/` and `backups/`. Two settings: the folder and the port.
- It needs a host that keeps a program running, keeps a folder, and allows WebSockets. A database-only or on-demand service can't run it. HTTPS comes from the host or from a small web server in front of it; the guide has a ready example of both.
- **Moving:** stop it, copy the folder, start it elsewhere, point the same web address there. Nothing changes in the app. With a different address, the old server is told the new one (`puffling-server moved-to`), and apps that connect follow it once the new server accepts their key; the address can also be changed by hand in Team.
- **Backups:** every day while running, into `backups/`, for 14 days. The guide says to copy the folder off the machine as well, as these don't help if it's lost. `puffling-server check` tests a backup.
- Deleted boards can be brought back for 30 days. History is kept as in the app: 90 days or 5,000 entries for each board, whichever is larger.
- Limits: 20 MB for one change, 50 changes a second for each computer, 10 tries a minute at joining from one address. Names, ids and paths are checked as if hostile.
- It logs connections and errors, never the content of boards.

## 10. Versions
- One **format number** covers messages and stored data. It goes up whenever an older program could misread or drop something.
- App and server must have the same number. Otherwise the cloud profile can be read but not changed, and says which side needs an update. Waiting changes stay until then.
- The server's data is upgraded at its first start after an update, after a backup.
- When automatic updates come to the app, they hold back a version the team's server can't talk to yet. They aren't needed for the team version.
- Local boards aren't affected.

## 11. For the builder
- `kanban-core` ops touch pages and files on disk directly. Both sides need `apply` without that: put pages and files behind a small trait, with folders for the app and the database for the server. Recycle Bin calls stay on the app's side.
- `still_current`, the undo check, compares against the board as the server has it.
- `Author` stays (person or AI). Activity entries, comments and a card's last move get an optional person id beside it. Local boards leave it empty.
- The app can already switch data folders while running; switching profile uses that.
- Merging (§6) is a pure function in `kanban-core`.
- Crate, module and message names, and the database tables, are the builder's.

**Must be tested**
- Random changes by three simulated people, with lost, repeated and late messages and restarts in between: all end up the same, and every change is applied, refused with a reason, or waiting.
- Every row of the table in §6. Merging pages in both directions, with code blocks, media and kept-as-written Markdown.
- Switching profiles and any cloud failure leave the local data folder byte for byte the same.
- A removed person's key, a member trying owner actions, forged names, oversized and malformed messages.
- A server restored from yesterday's backup: today's changes come back from the apps, and nobody's copy is removed.
- Two new pages, and two new files, with the same name, made without a connection.
- A server stopped in the middle of a change. Moving the folder to another computer.

## 12. Order of building
Each step ends with something that works and is tested.
1. Shared rules in `kanban-core`: people, change, merging, neighbours, the trait.
2. The server: joining, ordering, storing, backups.
3. Sending and receiving in the app, without new looks, against a server on this computer.
4. Mockups, then the screens of §3.
5. Files, then AI access. Who's here was moved to step 4, as it's one of its screens.
6. A trial with the team on a real host.
