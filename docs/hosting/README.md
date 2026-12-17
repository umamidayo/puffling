# Run a Puffling server for your team

`puffling-server` keeps your team's shared boards and passes everyone's changes on. One server is for one team. You can run it on a rented server or on a computer of your own, and move it later.

> **New:** this works, but hasn't been tried with a whole team on a rented server yet. Shared boards can't hold files, and an AI can't reach them yet.

**You need**

- a computer that stays on, with Linux or Windows. The smallest rented one is enough for a small team.
- a web address that leads to it, such as `boards.example.com`, so that the connection is encrypted (https).

Everything the server knows is in **one folder**. Whoever can open that folder can read your boards.

## With Docker

This sets up the server, and Caddy in front of it for https.

1. Let your web address point to the computer, and open its ports 80 and 443.
2. Get Puffling's source, and go to the folder `docs/hosting` in it.
3. Write your address in a file called `.env`:
   ```
   PUFFLING_ADDRESS=boards.example.com
   ```
4. Make the folder for your data. The server runs as user 1000, without special rights:
   ```
   mkdir data && sudo chown 1000 data
   ```
5. Start it. The first time takes a few minutes:
   ```
   docker compose up -d --build
   ```
6. Get your own link, and put your address in it:
   ```
   docker compose logs puffling
   ```
   If it says that it can't write to its folder, repeat the `chown` of step 4.

The link works once and makes you the owner. From then on you invite people in Puffling.

## Without Docker

1. Install [Rust](https://rustup.rs), get Puffling's source, and build the server in its main folder:
   ```
   cargo build --release -p puffling-server
   ```
   The program is then `target/release/puffling-server`. It needs nothing else.
2. Run it: `puffling-server --folder /path/to/your/folder --port 8484`
3. Put a web server with https in front that passes everything on to port 8484, also WebSockets. With Caddy that's two lines:
   ```
   boards.example.com {
       reverse_proxy localhost:8484
   }
   ```
4. Let your system start both by themselves, and keep port 8484 closed to the outside.

On a computer at home you also need a way in from outside: open ports 80 and 443 in your router, or use a tunnel service. Without https, anyone on the way can read along and use your key.

## Commands

With Docker, write `docker compose exec puffling puffling-server` in place of `puffling-server`. Without it, add `--folder` and your folder.

| Command | What it does |
|---|---|
| `puffling-server owner-link` | A new link for the owner, if you've lost your computer. It works for a day. |
| `puffling-server check <backup>` | Says whether a backup is whole, and what's in it |
| `puffling-server restore <backup>` | Goes back to a backup, while the server is stopped |
| `puffling-server moved-to <address>` | Sends everyone's Puffling to the new address |

## Backups

Every day the server puts a copy in `backups`, in its folder, and keeps the last 14. **Copy them to another computer now and then:** they don't help if this one breaks. A backup holds everything, so keep it as safe as the server.

**To go back to one,** with Docker:

```
docker compose stop puffling
docker compose run --rm puffling restore /data/backups/puffling-2026-12-13.db
docker compose start puffling
```

What was there before is set aside, not deleted. What people did since the backup comes back from their own computers when they connect. Then look through the list of people: someone you removed after the backup was made is back in. Whoever joined after it needs a new link.

## Move to another computer

1. Stop the server: `docker compose down`
2. Copy the server's whole folder to the new computer. With Docker, get Puffling's source there first, and copy `data` and `.env` into its `docs/hosting`. Then run `sudo chown -R 1000 data` there.
3. Start it there.

If the web address stays the same, let it point to the new computer, and you're done. Nobody has to join again.

If it's a new address, tell the old server **before** you start it again:

```
docker compose run --rm puffling moved-to https://new.example.com
docker compose up -d
```

(Without Docker: `puffling-server moved-to https://new.example.com`, then start it.) Leave it running until everyone has connected once. **Never let the old one run without this:** people's changes would end up in two places.

## Update

Make sure there's a backup of today. Get the new source into **the same folder** (if you unpack it somewhere else, take `data` and `.env` along, or you'd start with an empty server), and run `docker compose up -d --build`. Everyone needs a version of Puffling that fits; the app says so if theirs doesn't.
