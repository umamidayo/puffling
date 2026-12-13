# Redesign Build Plan (all five parts)

**Spec:** `../specs/2026-12-12-redesign-design.md`. The owner approved it and asked for all parts to be built in one go (2026-12-13), with tests at each checkpoint, a report at the end, and a question whenever a limitation or blocker appears. Built inline on branch `redesign`; one commit per task.

## Constraints

- iced =0.14.0, no new dependency. Every width from 480 up keeps every control reachable.
- The change is applied first; effects play on top. No frames are asked for while nothing moves. Animations off jumps to the end state.
- Never run against the owner's data folder; never take over the screen. Looks are checked with off-screen pictures (`cargo test shots -- --ignored`).

## Decisions

- **Tilt trial, done:** `window::screenshot` took 3–5 ms at 680 × 420 and the turned text stayed sharp. Part 5 crops it and draws it with a clip area larger than the card.
- **Motion:** `app/anim.rs` owns every duration and the on/off switch (`motion()`), thread-local like the effects so tests don't disturb each other. Controls keep their own hover state and ask for a redraw only while it changes.
- **Effects:** `widgets/fx.rs` holds sparks in one thread-local list and draws them in a top layer that ignores the mouse, at most 300. A click's sparks wait for the app's answer: `fx::failed()` cancels them.
- **Menus:** one open menu for the whole app (`app/menus.rs`: `MenuId`, its groups of strips), drawn by `widgets/popup.rs` as an overlay kept inside the window. Dropdowns, right-click menus, the column menu, View, Filter and Settings all use it.
- **Scrollbars and text boxes:** wrappers around iced's own widgets draw the look; iced keeps doing the scrolling and typing.

## Parts

1. Colors and surfaces · effects layer · buttons · cards · menus and dropdowns · column tops · tiles and choose-one · checklist · switcher · top bar · text boxes · scrollbars · color and icon panel · reach tests.
2. Messages · card sheet · colored circles · adding in place · Claude's changes.
3. Panel state and moving/resizing/folding · boards list and board colors · no-board screen and templates · empty places.
4. Full page Docs with the sliding list · formatting bar and `/` circles · box badges · sound wave player and volume.
5. Dragging with tilt · landing sparks · scroll marble · opening and closing · page slides.

## Review focus

1. A save that fails after a click: no tick, no sparks, the error shows.
2. A menu open while its target disappears (Claude deletes the column or card): the menu closes, nothing crashes.
3. Typing in a card while Claude changes the same piece: the typed text survives.
4. A board file from before this change, or with an unknown color: opens unchanged.
5. The window shrinking while a menu, panel or sheet is open: everything stays reachable.
