# Run a sync server

A sync server keeps the vaults of Plainshell the same on several computers. It stores them encrypted and cannot read them. [The user guide](guide.md#sync) explains how to use sync in the app.

- [Start it](#start-it)
- [Invite someone](#invite-someone)
- [Look after it](#look-after-it)
- [Settings](#settings)
- [Behind another proxy](#behind-another-proxy)
- [Opening it to everyone](#opening-it-to-everyone)

## Start it

You need:

- A computer that is always on, with a 64-bit Intel or AMD processor and [Docker](https://docs.docker.com/engine/install/). The smallest server that you can rent is enough.
- A domain, such as `sync.example.com`, that points to that computer.
- Ports 80 and 443 open to the internet.

1. Make a folder on that computer, and put [`compose.yml`](../packaging/server/compose.yml) and [`Caddyfile`](../packaging/server/Caddyfile) in it.
2. Next to them, make a file named `.env` with your domain:

   ```
   DOMAIN=sync.example.com
   ```

3. Start it:

   ```sh
   docker compose up -d
   ```

4. Open `https://sync.example.com/v1/about` in a browser. It shows the version of the server. The first time, getting the certificate can take a minute.

Caddy takes care of HTTPS. The app refuses to send anything to a server without it.

## Invite someone

Creating an account needs a code. This makes one:

```sh
docker compose exec sync plainshell-server invite
```

It works once, for 7 days. Do this for yourself first, then follow [the user guide](guide.md#sync). More computers of the same person need no code.

## Look after it

**Back it up.** This writes a complete copy, also while the server runs:

```sh
docker compose exec -T sync plainshell-server backup - > "sync-$(date +%F).db"
```

Run it every day with cron, and keep some copies on another computer. The vaults in them are encrypted, but someone who has a copy can try to guess the master passwords.

**Restore a backup** in the folder with `compose.yml`. This replaces everything on the server with `sync-2026-12-26.db`:

```sh
docker compose stop sync
docker run --rm -v plainshell_data:/data -v "$PWD:/backup:ro" alpine sh -c \
  'rm -f /data/sync.db* && cp /backup/sync-2026-12-26.db /data/sync.db && chown 65532:65532 /data/sync.db'
docker compose start sync
```

Nobody loses anything. Each computer notices that the server is behind, and brings back what is missing. Something that was deleted since the backup can appear again. Someone who changed their password since then has to sign in again with the old one, and can change it again afterwards.

**Update it:**

```sh
docker compose pull
docker compose up -d
```

Make a backup first. Update the server before the apps.

**See the accounts,** or delete one. The computers of a deleted account keep their vaults:

```sh
docker compose exec sync plainshell-server accounts
docker compose exec sync plainshell-server remove anna
```

**When something is wrong,** look at `docker compose logs`. The log never contains passwords, names of accounts or anything from a vault.

## Settings

The server reads these environment variables. `compose.yml` sets those that it needs.

| Variable | Meaning | Without it |
|---|---|---|
| `PLAINSHELL_SERVER_SIGN_UP` | Who can create an account: `closed`, `invitation` or `open`. With `compose.yml`, write `SIGN_UP=` and one of them into `.env`. | `invitation` |
| `PLAINSHELL_SERVER_LISTEN` | The address and port | `127.0.0.1:8470`, in the image `0.0.0.0:8470` |
| `PLAINSHELL_SERVER_DATA` | The folder for the database | `data`, in the image `/data` |
| `PLAINSHELL_SERVER_TRUST_PROXY` | `true` if a proxy tells who is asking, in `X-Forwarded-For`. Only set it if nobody can reach the server without the proxy, or they could guess passwords without a limit. | `false` |
| `PLAINSHELL_SERVER_VAULT_LIMIT` | The largest vault, in bytes | 5 MB |
| `PLAINSHELL_SERVER_MAX_ACCOUNTS` | How many accounts there can be | 1000 |

## Behind another proxy

If you already have one, such as Traefik or nginx, use only the `sync` part of `compose.yml` and send your domain to port 8470. Leave `PLAINSHELL_SERVER_TRUST_PROXY` on `true`, and do not open the port to the internet. nginx needs `client_max_body_size 10m;`, because it refuses large vaults otherwise, and `proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;`.

Two proxies in a row, such as Cloudflare before Caddy, also work. But the server then takes the first one for the visitor, so everyone shares the same limit for wrong passwords.

## Opening it to everyone

The code is ready for this, and switched off. To let anyone create an account, write `SIGN_UP=open` into `.env` and run `docker compose up -d`. The limits for tries, for new accounts from one address, for the size of a vault and for the number of accounts are there already, and people can delete their account in the app.

Before you do, you need:

- A privacy notice. The server stores the name of an account, when its computers were there and the encrypted vault. It uses internet addresses to limit tries.
- An address where people can report abuse.
- Backups that someone checks, and a try at restoring one.
- Someone who notices when the server is down, and does something about it.

For the main server of this project, also set `MAIN_SERVER` in [`form.rs`](../crates/app/src/sync/form.rs) to its address and make a release. The app then fills it in for everyone.
