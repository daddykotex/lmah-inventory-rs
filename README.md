# LMAH Inventory rewrite in rust

Use rust to learn the language but also improve performance and the footprint over the initial implementation in Scala.

## Requirements

- devenv
- direnv

Direnv will load the environment through devenv. This will get you the right rust tool chain setup as well as load your `.env` (see [below](#environment-variables)).

## Environment variables

You need a .env before you can go through the rest of this README.
Copy the `.env.example` into `.env` and update as necessary.

> To generate the value for the `LMAH_GOOGLE_CREDENTIALS`, use the following command:
`jq -c '. | tostring' < key.json`. The format will look like `LMAH_GOOGLE_CREDENTIALS='{"key":"value..."}'`


## Database

The data is stored into a SQLite database. In production it is continuously
replicated to Google Cloud Storage with [litestream](https://litestream.io)
(provided by `devenv`).

### Migrations

Schema migrations live in `./migrations` and are **embedded into the `cli`
binary at build time**: applying them only needs the executable and a path to
the database. No `sqlx-cli` install required.

```bash
# Apply pending migrations (the database file must exist)
cargo run --bin cli -- migrate --db-url sqlite://data/lmah.db

# Create the database file if it does not exist, then migrate
cargo run --bin cli -- migrate --db-url sqlite://data/lmah.db --create

# Only list migrations and whether they are applied
cargo run --bin cli -- migrate --dry-run
```

- `--db-url` defaults to `DATABASE_URL`. Both `sqlite://path/to.db` and a plain
  `path/to.db` work.
- On a server, run the binary directly: the release tarball ships it next to
  the server as `dist/cli`, e.g. `./cli migrate --db-url /var/lib/lmah/lmah.db`.
- Applied migrations are tracked in the `_sqlx_migrations` table, the same one
  `sqlx-cli` uses, so both tools can be used on the same database.

To add a migration, create a new file in `./migrations` named
`<YYYYMMDDHHMMSS>_<description>.sql` (or use `sqlx migrate add <description>` if
you have `sqlx-cli`). Rebuilding the `cli` picks it up.

## Development

### Server

We use `watchexec` (installed through `devenv`) along with `systemfd` to have hot reload.

> Shamelessly borrowed from [blog post](https://lucumr.pocoo.org/2025/1/19/what-is-systemfd/)

```
cargo install systemfd
```

Run the server in development mode with:

```bash
systemfd --no-pid -s http::8080 -- watchexec -r -- cargo run --bin server -- --db-url "sqlite://data/lmah.db
```

### Site JSON API

The public site's product lists (same bytes as `cargo run --bin cli -- sync-site --out <dir>`)
are served over HTTP for CI pipelines:

- `GET /api/site/robes_de_mariees`
- `GET /api/site/robes_de_bals`
- `GET /api/site/robes_de_meres`

Requests must send `Authorization: Bearer $LMAH_SITE_API_SECRET`. A missing/wrong token returns `401`.
`LMAH_SITE_API_SECRET` is required: the server refuses to start if it is unset or empty. Unknown names return `404`.

```bash
curl -fsS -H "Authorization: Bearer $LMAH_SITE_API_SECRET" \
  http://localhost:3000/api/site/robes_de_mariees -o robes_de_mariees.json
```

## Notes

### Initial onboarding (from Airtable)

Builds the production database from Airtable and publishes it as a litestream
replica that the deployed app restores from.

Do once:
1. google: Create bucket for SQLite litestream replica
2. google: Authorize the app URL for lmah-qa.lamarieealhonneur.com (app.lamarieealhonneur.com) is already authorized

This is a two-phase process: Airtable is first **exported to JSON files**, and
the database is then **imported from those files** (Airtable is not contacted
during the import). The JSON folder is the frozen source of truth for the
migration: the import can be re-run from it as many times as needed, and it
stays around as a backup of the Airtable data.

Requires in your `.env`:
- `LMAH_AIRTABLE_PAT` (scopes `data.records:read` and `schema.bases:read`) and
  `LMAH_AIRTABLE_URL`: only for the export (step 1).
- `LMAH_GOOGLE_PUBLIC_BUCKET_NAME`: for the import (step 3), used to rewrite
  product image URLs to the public GCS bucket.

And `key.json` (a service account with write access to the replica bucket) for
step 4.

1. **Export Airtable to JSON files** (`backup-airtable`). For every table of the
   base it writes `<Table>.schema.json` (fields, views) and `<Table>.data.json`
   (all records), plus `Produits.views.json`: the manual ordering of the site's
   gallery views, which the record data doesn't carry.
   ```bash
   BACKUP=data/airtable-backup-$(date +%F)
   cargo run --bin cli -- backup-airtable --out "$BACKUP"
   ```
2. **Create a new, empty database**: the import refuses to run on a
   database that already has data, so start from a fresh file:
   ```bash
   rm -f data/lmah.db data/lmah.db-wal data/lmah.db-shm
   cargo run --bin cli -- migrate --db-url sqlite://data/lmah.db --create
   ```
3. **Import the JSON files into the database** (`import-airtable-backup`). It
   reads the folder from step 1, maps the Airtable records to the app's tables,
   and ends with `✓ Import complete`:
   ```bash
   cargo run --bin cli -- import-airtable-backup --from "$BACKUP" --target sqlite://data/lmah.db
   ```
   If it fails partway, start again from step 2: the database must be empty.
4. **Replicate it once** to GCS. Use a **new** replica path (e.g. bump `v2` →
   `v3`) so it never mixes with a previous generation:
   ```bash
   GOOGLE_APPLICATION_CREDENTIALS=key.json \
     litestream replicate -once data/lmah.db gs://lmah-db-replica/lmah-qa/v2
   ```
   It should log `one-shot replication complete`.
5. **Optional: check the replica** by restoring it to a scratch file and
   comparing a few counts against the local database:
   ```bash
   GOOGLE_APPLICATION_CREDENTIALS=key.json \
     litestream restore -o /tmp/lmah-check.db gs://lmah-db-replica/lmah-qa/v2
   for t in clients products factures payments; do
     echo "$t: $(sqlite3 data/lmah.db "select count(*) from $t") / $(sqlite3 /tmp/lmah-check.db "select count(*) from $t")"
   done
   ```

Once replicated, keep the replica URL around and update the deployment code in
the `infra` repo to point at it. That config lives alongside the other
`databases.lmah` entries and looks like:

```nix
databases.lmah = {
  createGroup = true;
  settings = { replicas = [{ url = "gs://lmah-db-replica/lmah-qa/v2"; }]; };
};
```

> The deployment lives in a separate project, so applying the change happens
> there — just remember the URL has to be bumped to the new replica path.

### Restoring from the replica (disaster recovery)

If the server running the app is lost (or its local database is unusable), the
latest state can be recovered from the litestream replica. Litestream replicates
continuously, so at most the last few seconds of writes are lost.

1. Make sure the app (and its litestream) is **stopped**: nothing must be
   writing to the replica while you restore.
2. Restore the latest copy. `litestream restore` refuses to overwrite an
   existing file, so restore to a new path:
   ```bash
   GOOGLE_APPLICATION_CREDENTIALS=key.json \
     litestream restore -integrity-check quick \
     -o data/lmah-restored.db gs://lmah-db-replica/lmah-qa/v2
   ```3. Apply any migrations the current binary has that the backup doesn't (a
   no-op if it's up to date):
   ```bash
   cargo run --bin cli -- migrate --db-url sqlite://data/lmah-restored.db
   ```
4. Move it into place (`mv data/lmah-restored.db data/lmah.db`, or copy it to
   the new server) and start the app.

> On a fresh server you usually don't need to do this by hand:
> `litestream replicate -restore-if-db-not-exists` restores automatically when
> the database file is missing. The manual steps above are for working on a
> copy locally, or for checking a restore before putting it in place.

### Deployment

Experimented with Fly's Sprites.

Use a Nix Flake to try:

```
nix run github:jamiebrynes7/sprite-cli-nix
```

But transferring the file is harder than it seems.
