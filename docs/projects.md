# Docs, files and git branches

For people who keep a project (a game, an app, a book) on a board, and for the AIs that work on it.

## What a page shows

A page is a Markdown file. These are shown formatted:

| Written | Shown | How to change it |
|---|---|---|
| Text, `#` and `##` headings, `- ` lists, `> [!tip]` boxes, code | as you type it | click and type |
| `###` and smaller headings, `1.` and nested lists, quotes | formatted | click it, and edit its Markdown |
| Tables | formatted | the pencil beside it, or a double click |
| Tasks, `- [ ]` | a circle to tick | click the circle; click the words to edit |
| HTML and other things | as written | the pencil beside it |

**Done**, Escape, or a click elsewhere on the page shows the formatted text again. Type `/` on an empty line to add a table or a to-do.

The file is kept exactly as it was written, except for the parts you change.

The list of pages stays open until you close it with the small handle. Only in a narrow window does it make way for the page.

## Link a file or folder

- **In a page:** type `/` and pick **Link a file** or **Link a folder**, or right-click the text. Dropping a folder on the page links it too. You can also select words, press Ctrl+K and paste a path such as `C:\Work\notes.txt`.
- **On a card:** open **Links**, then pick **A file…** or **A folder…**, or paste a path.

In a page, hold Ctrl and click the link, or right-click it and pick **Open link**. In tables, lists and quotes, a plain click is enough.

| The link leads to | A click |
|---|---|
| a folder | opens it in Explorer |
| a document, picture or most code | opens it in its usual app |
| a script (`.py`, `.bat`, `.js`, `.lua`, `.html`…) | shows it in Notepad, and never runs it |
| anything else, such as a program | selects it in its folder |

## The project folder

Right-click a board and pick **Choose project folder**, or use **Board settings**. It is kept on this computer only, so everyone in a team can have the project in another place.

With a project folder:

- links to files in it start from that folder, so they also work on a teammate's computer
- the board gets a **Branches** tab, if you pick a git project: every branch with its last commit, how far it is ahead of and behind the main branch, and a button for its folder if it is checked out (also as a worktree)
- AI apps are told where the folder is

The Branches tab reads what is on this computer. It is read again when you open the tab, come back to the window, or click **Look again**. It never fetches, switches or changes anything.

## For AIs

- `get_board` gives `project_folder`, if the board has one.
- In a page: `[words](src/main.rs)` starts at the project folder; `[words](file:///C:/a%20b.txt)` is a whole path. Spaces and brackets are percent-encoded. `#L10` or `:10` at the end is allowed and ignored.
- In a card's `links`: `file:src/main.rs` or `file:///C:/a%20b.txt`, beside page titles and web addresses.
- Write tables, nested lists, tasks and `###` headings as ordinary Markdown.

## For developers

| What | Where |
|---|---|
| Reading Markdown to draw it | `crates/kanban-core/src/parts.rs` |
| Drawing it | `crates/kanban/src/app/docs/written.rs` |
| Links to files, and what a click may do | `crates/kanban/src/linked.rs` |
| Git | `crates/kanban/src/git.rs`, shown by `app/branches.rs` |
| New versions | `crates/kanban/src/app/update.rs`, installed by `setup/` |

An update works like this: the app asks GitHub for the latest release and compares its tag (`v1.2.3`) with its own version. **Update** fetches the release's `Puffling-Setup.exe`, checks its size and mark, and starts it with `update`, which installs and opens the app again. So a release needs that tag and a file with exactly that name.
