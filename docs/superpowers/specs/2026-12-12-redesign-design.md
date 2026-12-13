# Kanban redesign — design

**Date:** 2026-12-12, extended 2026-12-13 · **Status:** approved 2026-12-13
**Builds on:** `2026-12-11-kanban-design.md`. This document replaces its §5.1 (visual language: shapes and corner sizes) and §5.2 (motion), and the parts of its card window, boards list, Activity panel, Docs layout and first start that §3 below changes. Everything else there still stands.

Items marked **(owner)** were picked by the owner from working mockups. Items marked **(call)** are calls made while writing this; the owner can overturn them.

The later mockups are kept next to this file in `2026-12-12-redesign-mockups/` and open in any browser. They were tried by the owner, not tested, and are a guide to look and feel, not code to copy.

## 1. Intent

The owner finds the current look ugly and samey: "everything is a pill", stock dropdowns and checkboxes, and few animations. The app should feel physical and lively while staying quick and readable.

The owner's guiding idea: **"Give the user the ability to see and open the options, and hide the options behind a UI button."**

**Goals**
- One visual family: soft rounded shapes, dark floating surfaces, round icon badges, small sparks.
- Every control below replaced wherever the app uses it, not just on the board.
- Actions feel instant. The change is applied first and effects play on top.

**New things that came with the picks**
- Panels can be moved, resized and folded (§3.12), boards have colors (§3.13), and new boards can start from a template (§3.22).
- Type, priority and due date can be set while adding a card (§3.17).
- Card changes save one by one, without Save and Cancel (§3.16).

**Non-goals**
- No other new features. No changes to how Claude reads or changes boards, to files, or to how undo works.
- Saved data gains only an optional board color and the panels' side, width and folded state (with a separate folded state for Docs). Boards saved by today's version open unchanged.
- No light theme. No new dependency.

**This has failed if**
- any effect makes the user wait, or blocks a click, key or drag;
- text gets harder to read (moving labels, sparks over text that linger, low contrast);
- it looks boxy, has underlined tabs or a squared sliding toggle, or goes back to pills everywhere;
- the app uses the processor while nothing moves.

## 2. Rules that apply everywhere

- **Apply first, animate after.** A click changes the value, closes the menu and accepts the next input at once. **(owner: "should be nearly instant")**
- **Toolbar pointing effects are quiet:** the icon stays still, only its color and the name under it change. **(owner)** Click effects may be livelier.
- **Preferences → Animations off** makes everything jump to its end state, with no sparks, glow, tilt or rolling ball. The scroll symbol still shows, without moving parts.
- **Frames only while something moves,** as today.
- **All four themes.** The hex values here are Midnight's. Other themes get the same roles, mixed from their own tokens, and everything violet that isn't a fixed meaning follows the chosen accent. **(call)**
- **Text size 10–20** still scales text, and controls grow with it. Sizes below are at the normal 13 px.
- **Keyboard:** every shortcut in §5.3 of the main design keeps working. An open menu, row of circles or template box takes arrow keys, Enter and Esc. In the card window, Tab moves from piece to piece with a visible accent rim and Enter opens it. Anything that opens on pointing also opens on click. Moving through the whole app with Tab, which today's app can't do either, is not part of this. **(call)**
- **Small windows:** the app still works down to 480 × 400, with every control reachable.

### Surfaces and colors (Midnight)

| Role | Value |
|---|---|
| Window | `#0f1117` |
| Column | `#171c2a`, radius 20 |
| Card base | `#1c2234`, radius 14 |
| Floating strip or button | `#252c41` |
| Dialog or panel | `#1f2538`, radius 24 |
| Quiet badge | `#3a4463`; toolbar icon `#a9afc3` on `#222940` |
| Accent soft fill | `#2a2650`; ticked row `#322c63` |
| Accent / light accent | `#7c6cf6` / `#a99dfb` |

Surfaces have no outlines. Depth comes from color and shadow. Text fields are described in §3.21.

## 3. The picks

### 3.1 Cards and columns **(owner: floating cards with a color wash)**
- Cards sit raised on a soft column, with a small shadow. Pointing at a card lifts it 2 px, deepens the shadow and strengthens its color.
- The wash is 17% of the card's color over the card base, 25% when pointed at. The color is the card's own color if set, otherwise its type's, otherwise none. **(call: the order)**
- **Priority:** the hard stripe on the left edge goes, because it clips against the round corners. A small dot in the priority's color goes before its name, which the card already shows. **(call)**
- **Tags** become colored text with a dot, not pills. The "Claude" tag, due date, comments, checklist bar and linked page keep their place. **(call)**
- The card selected by keyboard gets a 1.5 px accent outline. Claude's changes look as in §3.18.
- Stacked arrangement and swimlanes use the same card and surface.

### 3.2 View switcher **(owner: growing icons)**
Three icons beside the board name: Board, Archive, Docs. The current one widens to show its name (and its count) on the accent soft fill, radius 12. Pages slide sideways in that order.
The same control replaces the tab chips in Preferences, Board settings and the icon picker. **(call)**

### 3.3 On/off switches **(owner: F4 compact tiles)**
Tiles 58 px high, radius 17, two per row (one when narrow). Round icon badge, name, and On or Off underneath. Turning on fills the tile from the bottom like liquid with about 36% of the setting's color; the badge lights and wiggles once.
Used for every on/off setting: Preferences, sounds, and which boards Claude can see. A setting's explanation shows under its name. Each sound is a tile with its Play and Choose file buttons beside it. **(call: these two layouts)**

### 3.4 Checkboxes **(owner: P4)**
A round 22 px circle pops and draws its tick; the row fills left to right with the ticked-row color (radius 13) and stays filled; small sparks come off the circle and the row's edge. Text is never struck through. Used for checklist items on cards. **(call: only there; settings use tiles)**

### 3.5 Dropdowns **(owner: D5 with Q3)**
- No menu box: separate strips, 42 px, radius 16, floating under the field. They open in about 110 ms, 10 ms apart.
- Pointing lights the strip's round badge, which tilts and grows slightly. The current choice stays lit, with a tick.
- On picking: value set at once, menu gone in 60 ms, the field flashes the choice's color for about 320 ms with about 10 sparks at its badge. The field shows the same badge.
- Menus stay inside the window, opening upwards when there's no room below. Esc or a click outside closes them.
- **More than 8 choices** (times, code languages, pages): a search box on top, and the list scrolls and opens at the current choice. **(call; suggested earlier, not answered)**
- The same strips are used for right-click menus, and the View and Filter menus. Picking a value on a card uses colored circles instead (§3.16).
- **Right click (owner, 2026-12-13)** also works in empty space (a column: add a card and its options; the board: add a column, View, Board settings), in Docs (pages, files, and each line or piece of a page) and in every text box (Cut, Copy, Paste, Select all).
- **Hints (owner, 2026-12-13):** resting on an icon-only button for 450 ms shows its name, and its keys if it has any; names that are cut off show in full the same way.

### 3.6 Top bar **(owner: H5 with L6)**
- One round three-dot button (38 px) at the top right. Pointing at it slides five round icons out to its left in about 120 ms: **View, Filter, Search, Activity, Settings**. They fold about 350 ms after the pointer leaves. Only the button opens them, not the empty space beside it. An open menu or a search keeps them out.
- Icons are gray and still. The one pointed at takes its color (violet, yellow, green, pink, blue) with its name underneath.
- Clicking the button keeps the icons out until it's clicked again, for touch and for people who don't hover. **(call)**
- **View** holds today's Layout panel and the swimlanes choice. View and Filter open as strips sorted into groups, side by side where there's room and scrolling where there isn't. Unlike other menus they stay open while you pick, and Filter lets you pick several. Numbers such as cards per row get − and +. **(call)** **Settings** offers two strips, Board settings and Preferences. **(call)** **Search** opens the search field in place; `/` and Ctrl+F open it too, and it stays while it has text. **(call)**
- With filters in use, the count shows on the Filter icon, or on the closed button. "Showing 3 of 12" stays beside the switcher.
- Archive and Docs show only the tools that work there, as now.

### 3.7 Action buttons **(owner: B3 with E1)**
- Dark, 38 px, radius 15, with a round 28 px badge on the left. Pointing lights the badge; the text stays still. The main button's badge is always lit. A delete button's icon is red.
- On click the icon becomes a tick (130 ms pop), the word changes (Saved, Deleted, Added; Cancel keeps its word), the button keeps its size, and about 14 sparks (4–7 px) burst from the badge for 400–500 ms.
- If the click closes the window the button is in, the window closes at once; the sparks finish on top of the board. **(call)**
- If the action fails, there's no tick: the button stays and the error shows as today. **(call)**
- Small icon-only buttons (close, remove, play) stay plain icons with a round hover.
- **Choose-one sets** (text size, theme): soft tiles, radius 12, no outline, filled with their color when chosen. **(call)**

### 3.8 Dragging **(owner: G2 crisp)**
- A card comes loose after 4 px and stays under the pointer **at the spot where it was grabbed** (today it jumps to the middle). It grows to 1.03 with a deep shadow.
- It tilts with speed, 5° at most.
- An accent-tinted gap shows where it will land. The other cards slide over in about 190 ms with a slight overshoot.
- On release it drops into place in about 150 ms and its neighbours nudge 3 px. Esc returns it.
- Columns, sidebar boards and settings entries drag the same way, without the tilt. **(call)**

### 3.9 Changing column **(owner: R2 sparks with R5's light-up)**
- When a card lands in **another** column: about 20 fine sparks (1.5–3 px, 0.3–0.55 s) leave the card's edge in the column's color, a quarter of them white, and the whole column glows in its color (24%, fading over 600 ms).
- Twice the sparks for finishing: the board's **last column**, since columns can have any name. **(call)**
- Plays for drags, Shift+arrows, "Move to…" and undo. Claude's moves look as in §3.18 and play no sparks. **(call)**

### 3.10 Middle-click scrolling **(owner: X3 with Y1)**
- A ring (radius 18) where you clicked. It shifts up to 11 px and stretches up to 14% towards where you're going, with one sharp arrowhead outside it pointing any way.
- Inside, a loose white marble (radius 9) with violet spots rolls the way you scroll, faster with speed, and bumps softly against the ring.
- In places that only scroll up and down, the arrow only points up or down. **(call)**
- The scrolling itself doesn't change: speed, click to stop, or hold, drag and let go.

### 3.11 Opening **(owner: Z2 for cards, Z3 for panels)**
- **Cards and other centered windows** (Preferences, Board settings, the color and icon picker) pop: scale 0.88 → 1.02 → 1 with a fade, 170 ms. They close to 0.94 with a fade in 100 ms.
- **Side panels** slide in from their side in 190 ms and out in 130 ms. With room they sit beside the board, which gives way and doesn't dim. Only when a panel has to cover the board (§3.12) does the board shift 28 px and dim. **(call: when it dims)**
- What's behind a window dims to 60% in 120 ms. Nothing waits for a closing window: another card can open straight away.

### 3.12 Moving panels **(owner: V2 with V3's strip)**
- The boards list and Activity are floating rounded panels (10 px gap, radius 20) beside the board.
- **Move:** drag a panel by its header to the other side. It shrinks to 0.97, and an accent-tinted slot shows where it will land (190 ms). Two panels on one side stand next to each other, the boards list outermost. **(call)**
- **Resize:** drag the inner edge, where a small grip lights up. It stretches slightly past the limit and springs back. Double-clicking the edge resets it. Widths: boards list 160–360 (200 at first), Activity 260–520 (340 at first). **(call)**
- **Fold:** dragging narrower than the smallest width folds the panel into a 52 px icon strip. Pointing at the strip opens the panel over the board (50 ms in, 250 ms out), clicking does too, and its pin button unfolds it again. Pinned and unfolded are the same thing. **(call)**
- Folded, the boards list shows its badges and Activity shows the round badges of its latest changes. **(call)**
- Side, width and folded state are remembered for the whole app, not per board. **(call)**
- The Activity icon in the top bar shows and hides that panel entirely; it is hidden at first, as today. **(call)**
- **Small windows:** below the widths where today's sidebar becomes a drawer, panels fold on their own and open over the board. What was remembered comes back when the window grows. **(call)**

### 3.13 Boards list **(owner: U8)**
- 48 px rows: a round badge in the board's color with its icon, the name, and "3 to do, 1 done" under it ("No cards yet" when empty). **Done** is the last column, everything before it is to do; a board with one column just shows its number of cards. **(call)** The current row is 56 px and adds a 4 px bar split by column colors.
- One accent-soft highlight (radius 14) glides to the clicked board in 200 ms. The board slides in from the direction moved in 170 ms.
- **Board colors:** picked automatically from the nine ready colors, changeable from the right-click menu. **(call)**
- "New board" opens a name box in the list (Enter or Esc) with the five templates of §3.22 as small icons under it; Simple board is already chosen. **(call)**
- Preferences stays at the bottom, also as a badge in the folded strip. Connecting an AI is a tab in Preferences, and it names Claude, Cursor, VS Code and other apps. **(owner)**

### 3.14 Column tops **(owner: AA2 count ring)**
- A 36 px round badge with the card count, inside a ring in the column's color that fills towards the card limit: full when there's no limit, yellow exactly at the limit, red above it, with one 260 ms shake and "1 over the limit" under the name.
- With filters on, the number stays the real count. **(call)**
- The three-dot button opens strips: Rename, Color and icon, card limit − and +, Archive all cards, Delete (only when empty). Double-clicking the name renames; dragging the top moves the column. The column's own icon sits small beside its name. **(call)**

### 3.15 Messages **(owner: BB2 little pile)**
- Bottom right, 300 × 50 px, radius 17, with a round badge, an accent Undo button and ×. Errors are dark red with a red badge and grow in height for long text. **(call: growing)**
- They slide in from the right in 200 ms. Older ones sit behind, smaller and shifted up so they clearly peek out (about 12 px). Pointing at the pile fans it out and stops every timer. Dragging one sideways more than 70 px throws it away.
- 5 seconds, errors 8, three shown, as today.

### 3.16 Card window **(owner: EE4 sheet with FF1 editing)** — `sheet.html`
The owner wants "fully detailed cards that users can view at a glance", with options hidden, edited "on each individual piece".
- **A 490 px sheet, radius 24, made for reading:** title; the details in a box tinted with the card's color; description; checklist with a progress ring; comments as bubbles; the last change, with small Archive and Delete icons, at the bottom. The last change opens the card's full history, which is there today. **(call)**
- **Details:** type, priority, due date, tags, color, linked page. Each is a round badge, a small label and its value. Empty ones show an outlined plus badge and a faint name.
- **Pointing at a piece** lights it and shows a small pencil. **Clicking a detail** pops its choices out as a row of 36 px colored circles with names, 16 ms apart, wrapping to more rows. Due date has quick choices plus a field for any date. Tags stay open so several can be picked. Types, priorities and tags end with a "New…" circle, as today. Linked page uses strips with a search box. **(call: the last four)**
- **Text is typed in place:** Enter saves (Shift+Enter for a new line in the description), Esc cancels, leaving the field saves. **A comment is the exception:** only Enter or its Post button posts it, and an unfinished one waits on that card as a draft until the app closes. **(call)** "Add an item" and "Write a comment" are quiet lines. Ticking works directly. Comments keep their code button.
- **No Save or Cancel.** Each change saves at once and shows a message with Undo. Changes to the same card replace that card's message instead of piling up; its Undo takes back the latest. Ctrl+Z in the sheet goes further back through your changes to this card and stops there; while typing it only undoes typing. **(call)**
- **If Claude changes the open card,** the pieces update with the look of §3.18, except the one being typed in, which keeps the typed text. If Claude changed that same piece, "Keep mine" and "Show Claude's version" appear under it, as in Docs today, and nothing is overwritten before you choose. If Claude archives or deletes the card, the sheet closes and a message offers Undo; with unfinished typing it stays open and says so. **(call)**
- **A checklist change touches only its own item.** The checklist is saved as one list, so each tick or edit is made on the newest saved list, not on the copy the sheet opened with. **(call)**
- Esc closes one layer at a time: choices or typing first, then the sheet.

### 3.17 Adding **(owner: GG4)** — `adding.html`
- "Add card" at a column's end becomes a blank card in place: accent outline, 150 ms pop, and round buttons for type, priority and due date that open the colored circles of §3.16.
- Enter adds it, the card pops, the count ring pulses, and the next blank is ready. Esc cancels. Clicking away adds the card if it has a title, and otherwise removes the blank. **(call)**
- N still adds a card to the selected card's column. Adding in a swimlane still gives the card that lane's value.
- A narrow strip after the last column slides open into a new column (200 ms) and takes its name.

### 3.18 Claude's changes **(owner: HH5 quiet)** — `claude.html`
- A moved card fades out (140 ms) and fades in at its new place (180 ms) with a soft violet wash that clears over 2.6 seconds. New cards fade in the same way. A changed value rolls from old to new. The count ring pulses.
- The message with Undo and the small "Claude" tag stay. No glow outline, sparks, trail or lasting badges.

### 3.19 Docs **(owner: page 11, Tools 1, Box 2)** — `fullpage.html`
- **The page gets nearly the whole window.** Opening Docs folds the boards list to its strip, and leaving Docs brings it back. If you unfold it while in Docs, Docs remembers that. **(call)** Text runs up to 1000 px wide (860 today). **(call)**
- **Switching pages:** a small handle on the page's left edge, near the top beside the title, is clicked or dragged. The whole page slides 236 px aside (210 ms) and shows the list underneath: pages with the gliding highlight, New page, then Files. Renaming, deleting and opening files work as today. Picking a page slides it back.
- In windows too narrow for that, the page slides as far as the list needs. **(call)**
- **Formatting:** selecting text brings up a small round bar above it with bold, italic, code and the kinds of line. `/` on an empty line opens the kinds as round choices with names. Today's always-visible bar goes away. The `/` choices also hold Code file and Media file. **(call)** All of today's keys still work.
- **Tip, Warning, Note and Danger** boxes carry a round icon badge on their top left corner. Clicking the badge changes the kind.

### 3.20 Sliders and sound **(owner: JJ3 sound wave)** — `sound.html`
- **Player:** round accent play button, name and time, and the sound's own shape as 72 rounded bars. Played bars are accent. Clicking or dragging anywhere jumps there, and bars near the pointer swell while dragging.
- The shape is worked out from the file in the background and kept while the app runs. Until then, and when it can't be read, the bars are even and the player still works. Where a file doesn't say its length, the shape gives it. **(call)**
- **Volume:** 20 rising bars, in steps of 5%. Arrow keys work on both.

### 3.21 Small things **(owner: scrollbar 1, text box 1, picker 3)** — `small.html`
- **Scrollbars:** a capsule, 6 px at rest, 13 px and violet when pointed at, that squeezes a little at the ends.
- **Text boxes:** a dark well (`#12151f`, radius 15) that lightens and gets a 2 px accent rim with a soft glow while typing. Errors: a red rim, one small shake and the reason underneath.
- **Color and icon in one panel:** ready colors and recent ones on the left, your own color behind a plus (square, hue bar, code); icons on the right with a find box, and "My icons" with Upload. Things that have no icon, such as cards, show only the color half. **(call: what goes where)**
- Choices apply at once, without an Apply button. Dragging in the square shows live but saves once, when the mouse is let go. **(call)**
- **Small empty places** (empty column, no search results, empty archive, no page open): one or two faint cards and a short line, with the one button that helps, such as "Clear search". **(call)**

### 3.22 No board open **(owner: KK4 with LL2)** — `newboard.html`
- At rest: faint cards that bob gently, "No board open", and one New board button.
- Clicking it stretches the button into a wide box (about 570 × 100 px, 210 ms) with five templates as round icons. Pointing at one, or reaching it with the arrow keys, makes the floating cards fly into that board's columns (240 ms). Clicking makes the board, with its name ready to type over. Esc or a click elsewhere closes the box.
- The boards list and the three-dot button stay on this screen, the button with only Settings → Preferences, so the theme and data folder can be set before the first board. Today no window opens without a board; that changes. **(call)**
- **The bobbing stops when the window isn't in front.** It is the only thing that moves without being asked, so it runs at 30 frames a second at most. **(call)**
- **A first start shows this screen** instead of making "My board" on its own as today. **(call)**

The last two templates end in Done, unlike the mockup, because the last column counts as finished (§3.9, §3.13).

| Template **(call)** | Columns | Types and priorities (today's sets) |
|---|---|---|
| Empty board | none | Software |
| Simple board | To do, Doing, Done | Software |
| Bug list | New, Fixing, Fixed | Software |
| Week plan | Mon, Tue, Wed, Thu, Fri, Done | Personal |
| Ideas | Maybe, Next, Building, Done | Simple |

### 3.23 Name, icon and installer **(owner: Puffling, leaning out with a round paw)**
- The app is called **Puffling**. The data folder (`Kanban`), the MCP server name and the crate names stay, so nothing is lost or disconnected.
- The icon is a green card. Pointed at, a fluffy violet Puffling leans out from behind it and a round paw takes the edge, both at once (260 ms); then its two feathers wiggle (0.75 s). It never blinks. At rest the card is in the middle. It lives in the title bar, the installer and the welcome; in the installer it leans out and hides again by itself. Windows' own icons are still pictures of the card.
- The installer is the app's own program with a mark at its end (`make-installer.sh`). It installs for the current user without admin rights: `%LOCALAPPDATA%\Programs\Puffling`, a Start menu shortcut, an optional desktop icon, and an entry in Windows' list of apps. Running copies are renamed aside, so updating works while the app or Claude has it open. Removing it never touches the boards.
- The folder can be changed in the installer, also when updating: the app then moves. It always gets a folder of its own called Puffling. An update and the remover find it through Windows' list. The remover works from the temp folder, because Windows can't move a running program to another drive.

### 3.27 Links **(owner asked for them; the details are calls)**
- A card has a list of links: pages of the board and web addresses. In the card's window a click on one opens it (the page in Docs, the address in the browser) and a pencil beside them opens one search box where pages go on and off and a pasted address is offered as a new link. On the board one link is an icon that opens it; several are an icon with their number.
- In a page, `[[` opens a list of cards and pages (also in the `/` menu). Pages are written `[[Page]]` like in Obsidian and follow a rename; cards are written `[Title · Column](card:id)`, and the words follow the card whenever the page opens or the board changes.
- A click on a card or page opens it; Ctrl+click opens a web address, also one that is just typed. A right click offers "Open link". Only http and https addresses are opened.
- Under a page's title are the cards that link to it.
- Boards written before this have one `linked_doc`, which is read as a list of one. An older copy of the app doesn't know the list and drops it when it saves a board.

### 3.28 Pictures and videos **(owner: in the app, like Obsidian; the details are calls)**
- An address that plainly names a picture, pasted on an empty line, turns into that picture: it is fetched once and kept with the board's files. Any other address stays as it is, because fetching can use up a one-time link; a right click offers "Show as a picture".
- A click on a picture shows it large over the whole app: scroll to zoom, drag to move, arrows for the page's other pictures, Esc to close, and a button that opens it in Windows' own app.
- A video shows its first picture with a play button, and plays in the page with Windows' own media engine, so the app carries no player. One sound or video plays at a time. What Windows can't play opens in the video player as before. YouTube opens in the browser: playing it here would take a whole web browser.

### 3.26 Sounds **(owner's picks, from a page with five for each moment)**
- You move a card: "crisp snap", three takes. The AI changes something: "card pushed across", three takes. A notification: a desk bell. A card reaches the last column: the card lands, then four plucked notes climb.
- Takes take turns and differ a little in speed **(call)**. Every sound begins at once, so a card is heard as it is dropped, and a new sound fades out the one before it.
- The cards are recordings by Kenney (CC0); the bell and the notes are made for the app. Your own file can still replace any of them.

### 3.25 In the tray **(owner asked for it, with a menu in the app's own style)**
- Preferences → General: "Stay in the tray" and "Start with Windows", both off at first **(call)**. With the first on, an icon stays beside the clock and closing the window hides it (after saving, and audio stops); reminders and the AI's changes keep coming. Starting with Windows then opens no window.
- A click on the icon opens the window; so does starting the app again, or clicking a notification. A right click opens the menu: the Puffling leaning out, "Open Puffling" and "Quit", as strips like in other menus. Arrows, Enter and Esc work; a click elsewhere closes it.
- The menu is a second window that waits hidden, so it opens at once without slowing the app down. Its round corners have hard edges, because see-through windows don't work on every computer.
- The installer asks the app in the tray to quit first, keeps "Start with Windows" pointing at the right program, and removes it with the app.

### 3.24 Welcome **(owner asked for an onboarding; the steps are a call)**
- Shown once, on a first start without boards; Preferences → General opens it again. Four steps: hello, the look (themes as small boards, and accents, applied at once), an AI app (one click, only for apps found on the computer, nothing without a click), and the first board (the templates of §3.22).
- The Puffling ducks and leans out again at each step. A step slides in (170 ms) from the side it lies on. Enter goes on, the arrows go back and forth, Esc or Skip ends it.

## 4. Approaches

1. **Our own widgets on the current toolkit (chosen).** Restyle what iced 0.14 allows, and draw the rest (ticks, liquid, sparks, marble, menus) with its canvas and overlays. Keeps the native app, its data and its tests. Costs the most drawing code.
2. **Only restyle iced's stock widgets.** Far less work, but stock dropdowns and checkboxes can't do the strips, sparks or tiles the owner picked.
3. **Move to another toolkit, or web tech.** Animations would be easier, but it means rewriting the whole interface, and the main design rules out web tech.

The owner's picks rule out 2, and the main design rules out 3, so 1 is the sensible way.

## 5. How it fits the code

The builder may arrange this differently.
- `theme.rs`: the new roles and styles in one place. Old chip, pill and stripe styles are removed once unused.
- `widgets/`: one small file per new control: button, dropdown, tile, checkbox, switcher.
- **One effects layer** on top of the window draws all sparks, so effects outlive the thing that started them. It ignores the mouse, and holds at most 300 sparks.
- **One set of colored circles and one gliding highlight,** shared by the card window, adding, docs, the boards list and the page list.
- `kanban-core`: an optional board color with its own undoable change, and the templates beside today's presets. Panel state goes in `prefs.json`.
- `app/anim.rs` keeps all timing, so tests can step through time.
- The scroll symbol goes in `widgets/hold_scroll.rs`, which already wraps the window, with iced's own marker made invisible.

**Known limits of iced 0.14**
- **It can't rotate a live card.** The tilt needs a picture of the card: a window screenshot, cropped, drawn turned. This is untested. It's tried first; if the picture is late, blurry or flickers, cards drag without the tilt, and the owner is told. Nothing else depends on it.
- **It can't fade a whole window at once.** The fade is made from the window's own colors plus a cover over its contents that clears. If that looks wrong, windows pop without the fade. Claude's moved cards fade the same way, with a cover in the column's color.
- **It doesn't say where selected text is on screen.** The small formatting bar then sits above the spot where the mouse was let go, or above the text block when selecting by keyboard.

## 6. Build order

This is too much for one plan. It is built in five parts, each with its own plan and each ending in a working app the owner can try before the next begins.
1. **Shapes and controls** (§3.1–3.7, 3.14, 3.21 except the small empty places): try the card tilt first, then colors and surfaces, cards, columns, buttons, strips, tiles, checkboxes, switcher, top bar, text boxes, scrollbars, picker.
2. **Cards** (§3.15–3.18): messages, the card window, adding, Claude's changes.
3. **Panels and boards** (§3.12, 3.13, 3.22, small empty places): moving panels, boards list, board colors, templates.
4. **Docs and sound** (§3.19, 3.20).
5. **Motion** (§3.8–3.11): dragging, sparks, scroll symbol, opening and closing, page slides.

## 7. Testing

- Existing tests keep passing; those about the old top bar, card window (Save, Cancel, shortcuts while it's open), sidebar, toolbar and first start change to the new behavior.
- **Timing** with stepped time: start, middle and end states; Animations off jumps; nothing asks for frames when idle.
- **Behavior:** the value changes on the click itself; a second card opens while the first closes; a menu stays inside the window; sparks play only on a column change; a failed action shows no tick; each card edit saves once and can be undone; typed text survives a change by Claude, to the same piece too; ticking an item keeps Claude's changes to other items; dragging in the color square saves once; a board without a color opens; panel state survives a restart and a too-small window; every template makes the board in the table.
- **Reach:** every control can be reached at 480, 859, 1000 and 1280 px wide, at normal and largest text.
- **By eye:** the real app in all four themes, at rest and in use, with a real mouse including its wheel button.

## 8. Left to the builder

Exact easing curves where no number is given, spark paths, tick drawing, how menus are layered, and the mixes for the other three themes. The mockups' numbers are the target; where the real app needs a slightly different one to feel the same, the feel wins.
