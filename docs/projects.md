# Docs, files and git branches

For people who keep a project (a game, an app, a book) on a board, and for the AIs that work on it.

## What a page shows

A page is a Markdown file. These are shown formatted:

| Written | Shown | How to change it |
|---|---|---|
| Text, `#` and `##` headings, `- ` lists, `> [!tip]` boxes, code | as you type it | click and type |
| `###` and smaller headings, `1.` and nested lists, quotes | formatted | click it, and edit its Markdown |
| Tables | formatted | click a cell and type; Enter goes to the next one. **Add row** and **Remove row** are under the table, the pencil shows its Markdown |
| Tasks, `- [ ]` | a circle to tick | click the circle; click the words to edit |
| HTML and other things | as written | the pencil beside it |

**Code is colored** by the language after the ` ``` `, or by what it looks like when there is none: PowerShell, Bash, Git, Rust, JSON, Python, JavaScript and TypeScript, SQL, YAML, Lua and Luau, shaders (GLSL, WGSL, HLSL), C, C++, C#, Java and TOML. Other languages stay plain. Changes in the Branches tab are colored by the file's extension. To add a language, add a `Lang` and its `rules` in `crates/kanban/src/code.rs`.

**Done**, Escape, or a click elsewhere on the page shows the formatted text again. Type `/` on an empty line to add a table or a to-do.

The file is kept exactly as it was written, except for the parts you change.

## Find your way

- **Search the pages**, above the list, finds words inside every page (Ctrl+F). Click a line that was found to go to it.
- Under the open page are its headings. Click one to go there.
- Put pages in **folders**, as told below.

The list of pages stays open until you close it with the small handle. Only in a narrow window does it make way for the page.

- **Long tables** (8 rows or more) have a box that filters the rows, and arrows beside the headings that sort them. This only changes what you see, never the page.

## Folders for pages

- **Move a page:** drag it onto a folder in the list, or right-click it and pick **Move to folder…**. To take it out, drag it onto **No folder**.
- **Make a folder:** click the folder button beside **New page**. An empty folder is gone once you switch boards or close Puffling; it stays when it has a page.
- **Right-click a folder** to add a page to it, rename it, or remove it and keep its pages. Each is one step to undo; on a shared board, one step for each page.
- Click a folder to close or open it. Puffling remembers that for each board on this computer.

A folder is only the start of its pages' names: `Engine - Sound` is the page Sound in the folder Engine, and its file is `Engine - Sound.md`. So a page already named like that shows in a folder, and there are no folders within folders. Links follow a page that moves. Its name without the folder still finds it, for people and AIs, as long as only one page has that name. AIs move pages with `rename_doc`.

## Icons and colors for pages and folders

Click the icon beside a page's title, or right-click a page or folder in the list and pick **Color and icon**. Choose a built-in icon or your own picture, and a color. **No icon** and **The theme's own** bring the plain look back. The look follows a page or folder that is renamed or moved, and can be undone. On a shared board everyone sees it, but a picture of your own shows only on your computer.

For developers: looks are in `board.json` under `looks`, by the page's title in lower case, or the folder's name with ` - ` after it. They change with the `SetDocLook` op. A Puffling older than 0.5.0 drops them when it saves the board, so restart AI apps after an update.

## Give a page to someone

Click the folder button beside the page's title, or right-click the page and pick **Show in Explorer**. Its file is selected there, ready to copy, mail or drag. It is a Markdown file (`.md`), which opens in any text editor. Pictures and other attachments are separate files, in the folder for attachments beside the pages.

## See what changed

Open **Activity** and click a page edit: old lines are red, new ones green. **Undo** takes back only those lines, so edits made since stay. If the same lines were changed again, Puffling says so and changes nothing. AI apps are named there, such as Codex or Claude; on a shared board it says whose AI it was.

## Finished cards

A last column with more than 20 cards shows the 20 that changed last, and **Show older** under them. Searching and filtering look through all of them. To archive old ones by themselves, open the column's menu and set **Archive old** to 7, 14, 30 or 90 days. It happens when the board opens, and can be undone. It's off at first, and not there for shared boards.

## Link a file or folder

- **In a page:** type `/` and pick **Link a file** or **Link a folder**, or right-click the text. Dropping a folder on the page links it too. You can also select words, press Ctrl+K and paste a path such as `C:\Work\notes.txt`.
- **On a card:** open **Links**, then pick **A file…** or **A folder…**, or paste a path.

In a page, hold Ctrl and click the link, or right-click it and pick **Open link**. Links to pages, cards, branches and commits open at a plain click. In tables, lists and quotes, a plain click is enough.

Point at a link to see what it leads to: a doc page by its name, a file by its whole path, and whether it needs Ctrl.

| The link leads to | A click |
|---|---|
| a folder | opens it in Explorer |
| a document, picture or most code | opens it in its usual app |
| a script (`.py`, `.bat`, `.js`, `.lua`, `.html`…) | shows it in Notepad, and never runs it |
| anything else, such as a program | selects it in its folder |

## Branches and commits

- **Link a card to its branch:** open the card's **Links** and pick the branch, or paste a commit's hash. The card then shows the branch in the color of how far it is: green is ahead of the main branch, yellow is ahead and behind, gray is merged, the same or gone.
- **Click a branch**, on a card, in a page or in the Branches tab, to see its cards, what isn't committed yet, its commits and its changed files. Click a commit or file to see its changes. Escape goes back.
- **In a page**, a branch, commit or file written as code is a link by itself: `` `feature/shadows` ``, `` `6b83fef` ``, `` `src/shadow.rs:54` ``. The end of a path is enough if only one file has it. In ordinary text, hold Ctrl to click a file.

- **In a card's text, checklist and comments**, commits and branches are links too, and so are `[[page names]]` and web addresses. A branch without `-`, `_` or `/` in its name, such as `main`, has to be written as code.

All of this needs a project folder.

## The project folder

Right-click a board and pick **Choose project folder**, or use **Board settings**. It is kept on this computer only, so everyone in a team can have the project in another place.

With a project folder:

- links to files in it start from that folder, so they also work on a teammate's computer
- the board gets a **Branches** tab, if you pick a git project: every branch with its last commit, how far it is ahead of and behind the main branch, how many files aren't committed yet, its cards, and a button for its folder if it is checked out (also as a worktree)
- AI apps are told where the folder is

The Branches tab reads what is on this computer. It is read again when you open the tab, come back to the window, or click **Look again**. It never fetches, switches or changes anything.

## For AIs

- `get_board` gives `project_folder`, if the board has one.
- In a page: `[words](src/main.rs)` starts at the project folder; `[words](file:///C:/a%20b.txt)` is a whole path. Spaces and brackets are percent-encoded. `#L10` or `:10` at the end is allowed and ignored.
- In a card's `links`: `file:src/main.rs` or `file:///C:/a%20b.txt`, beside page titles and web addresses. Also `branch:feature/x` and `commit:1a2b3c4`; link a card to the branch it is worked on.
- In a page: `[words](branch:feature/x)` and `[words](commit:1a2b3c4)`, or just the name or hash as code.
- `edit_doc` changes one part of a page, such as a table row, without writing the page anew. `search_docs` finds words in all pages.
- `write_doc` replaces a whole page. Read an existing page with `read_doc` first: it refuses when the page was never read or changed since. `edit_doc` and `append_to_doc` need no reading, and keep what others wrote.
- On connecting, an app gets a short guide (`GUIDE` in `crates/kanban/src/mcp/mod.rs`).
- Write tables, nested lists, tasks and `###` headings as ordinary Markdown.

## For developers

| What | Where |
|---|---|
| Reading Markdown to draw it, and changing a table's cells | `crates/kanban-core/src/parts.rs` |
| Drawing it | `crates/kanban/src/app/docs/written.rs` |
| Links to files, and what a click may do | `crates/kanban/src/linked.rs` |
| What a link says it leads to | `leads_to` in `crates/kanban/src/app/docs/mod.rs`, shown by `widgets/lead.rs` |
| Page edits in the log, as changed lines | `crates/kanban-core/src/ops/lines.rs` |
| Git | `crates/kanban/src/git.rs`, shown by `app/branches.rs` |
| New versions | `crates/kanban/src/app/update.rs`, installed by `setup/` |

`activity.jsonl` keeps a page edit as `patch_doc`: the changed lines and where they were. Older entries with whole pages (`write_doc`) are shortened when the app starts. Only logs on this computer have `patch_doc`; a shared board's server refuses it, and an app older than this version skips those lines.

An update works like this: the app asks GitHub for the latest release and compares its tag (`v1.2.3`) with its own version. **Update** fetches the release's `Puffling-Setup.exe`, checks its size and mark, and starts it with `update`, which installs and opens the app again. So a release needs that tag and a file with exactly that name.
