# Security

**Found a problem?** Please don't open a public issue. Go to this repository's **Security** tab and click **Report a vulnerability**. Only the maintainers can see it there.

Tell us what you did, what happened, and which version you have. Only the newest version gets fixes.

## How Puffling keeps things safe

- It runs as a normal app, without administrator rights.
- Boards are plain files on your computer. Only if you join a team does Puffling connect to a server: the one your team runs. Whoever runs it can read the team's boards, but not your own.
- An AI app can only connect by starting Puffling on your computer. The app never listens on the network; only the separate team server does.
- You choose what an AI may do: read only, edit but never delete (the default), or full access. Hidden boards stay hidden from it.
- Files you add to boards and docs are checked and copied in under safe names.
