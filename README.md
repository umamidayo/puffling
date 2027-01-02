<div align="center">

<img src="docs/readme/puffling.svg" width="132" alt="The Puffling icon: a green card, with a shy purple bird leaning out from behind it">

# Puffling

**Boards, cards and notes for whatever you're planning.**<br>
A small, friendly app for Windows. Free, private and open source.

### [⬇ Download Puffling](../../releases/latest/download/Puffling-Setup.exe)

Windows 10 or 11 · no account needed

</div>

## What it does

Write each thing you want to do on a card. Move the card along as you go. That's it.

<img src="docs/readme/drag.gif" alt="Dragging a card from To do to Done">

**Every card has room for the details.** Click a card to add notes, a checklist, a due date, tags and colors.

<img src="docs/readme/card.gif" alt="Opening a card and ticking off its checklist">

**Your AI can help, if you want it to.** Connect Claude, Cursor, VS Code or another AI app, and just ask: *"Add the shopping to my board."* You see every change as it happens, and can undo it with one click.

<img src="docs/readme/ai.gif" alt="An AI adding two cards and moving a third">

**And there's more:**

- 📄 **Docs** beside your boards, with tables, to-do lists, pictures, sound and code
- 📁 **Link files and folders** from cards and docs, and link cards to **git branches** and see their work ([how](docs/projects.md))
- 🎨 **Make it yours:** themes, accent colors, icons and your own sounds
- 🔔 **Reminders** for cards that are due, with quiet hours
- 🌙 **Stays out of the way:** keep it beside the clock, and let it start with Windows (both in Preferences)
- 👥 **Work with your team** on shared boards, if one of you [runs a server](docs/hosting/README.md). This is new and still being tried out
- ↩️ **Undo** for everything, and an archive so nothing gets lost

## Install

1. **[Download Puffling-Setup.exe](../../releases/latest/download/Puffling-Setup.exe)** and open it.
2. Click **Install**. It takes about a second. Want it somewhere else? Click **Folder** first.
3. Click **Open Puffling**. It shows you around, and you can skip that.

<details>
<summary><b>Windows says "Windows protected your PC"?</b></summary>
<br>

Windows shows this for apps from small makers that haven't paid for a signing certificate. If you downloaded Puffling from this page, click **More info**, then **Run anyway**.

</details>

**Later versions come by themselves:** Puffling tells you when there's a new one, and **Update** installs it. From version 0.1.0, download and open the installer once more.

<details>
<summary><b>How do I remove it?</b></summary>
<br>

Open Windows **Settings → Apps**, find Puffling and click **Uninstall**. Your boards stay on your computer, in the `Kanban` folder inside your user folder. Delete that folder too if you don't want them anymore.

</details>

## Connect your AI

1. In Puffling, open **Preferences** and click **AI**.
2. Pick your app and click **Set it up for me**. It also replaces what an older Puffling added there. Claude Desktop and Claude Code are set up separately.
3. Restart that app. Done!

You decide what it may do: only look, make changes but never delete, or everything. You can also hide boards from it.

Using something else? Any app that supports [MCP](https://modelcontextprotocol.io) works. Choose **Other apps** to see what to fill in.

## Your boards stay yours

- **Everything is saved on your own computer**, as ordinary files in your user folder (`Kanban`). There is no account, and no cloud unless you join a team.
- **Nothing is tracked.** Puffling only goes online for a doc, to show the preview picture of a YouTube link or a picture whose address you paste into it, to ask GitHub for a new version (you can turn that off in Preferences), and for your team's server, if you join one.
- **A team's boards are on that team's server.** Whoever runs it can read them. Your own boards stay on your computer.
- **An AI only sees your boards if you connect one.** What it reads is then handled by that AI app, under its own privacy rules.

Found a security problem? Please [tell us privately](SECURITY.md).

## For developers

Puffling is written in [Rust](https://www.rust-lang.org) with [iced](https://iced.rs). You need Rust and the Visual Studio C++ build tools.

```
cargo run -p kanban              # run it
cargo test --workspace           # test it
bash make-installer.sh           # make the installer
```

Set `KANBAN_DATA_DIR` to an empty folder to try things without touching your own boards.

## License

[MIT](LICENSE). Puffling is built on the work of many others: see [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). The icons are from [Lucide](https://lucide.dev).
