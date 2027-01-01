# Security

**Found a problem?** Please don't open a public issue. Go to this repository's **Security** tab and click **Report a vulnerability**. Only the maintainers can see it there.

Tell us what you did, what happened, and which version you have. Only the newest version gets fixes.

## How Puffling keeps things safe

- It runs as a normal app, without administrator rights.
- Boards are plain files on your computer. Only if you join a team does Puffling connect to a server: the one your team runs. Whoever runs it can read the team's boards, but not your own.
- An AI app can only connect by starting Puffling on your computer. The app never listens on the network; only the separate team server does.
- You choose what an AI may do: read only, edit but never delete (the default), or full access. Hidden boards stay hidden from it.
- It asks GitHub for a new version when it starts and every 6 hours, and sends nothing about you. **Look for new versions** in Preferences turns that off. An update is only fetched when you click **Update**, over an encrypted connection, and only from this repository's releases. The installer isn't signed.
- A click on a link to a file never runs it. Folders open in Explorer, documents and plain text in their app, scripts in Notepad, and everything else is only shown in its folder. Links to other computers on the network aren't opened.
- The Branches tab only reads a project with the git on your computer. It changes nothing and contacts no server.
- Files you add to boards and docs are checked and copied in under safe names.
