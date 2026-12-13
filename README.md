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

The data is stored into a SQLite database.

We will use [`sqlx-cli`](https://crates.io/crates/sqlx-cli) to handle the database and its migrations. Install it with `cargo`:

```bash
cargo install sqlx-cli --no-default-features --features sqlite
```

Initialize with `sqlx database create"`.

Apply migrations with: `sqlx migrate run`.

### CLI migration

To migrate off Airtable, the `cli` binary in this project fetches directly from Airtable and loads into SQLite.

You want to start from a clean database every time you run the import:

```bash
rm data/lmah.db && sqlx database create && sqlx migrate run
```

> Note: by default, `sqlx database create` uses `DATABASE_URL`

Then sync the Airtable data into the fresh SQLite db:

```bash
cargo run --bin cli -- export-airtable --target data/lmah.db
```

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

### Initial migration

Do once:
1. google: Create bucket for SQLite litestream replica
2. google: Authorize the app URL for lmah-qa.lamarieealhonneur.com (app.lamarieealhonneur.com) is already authorized

Build the database locally from Airtable:

1. Create a clean database and run the initial migration:
   ```bash
   rm -f data/lmah.db && sqlx database create && sqlx migrate run
   ```
2. Sync the Airtable data into the fresh SQLite db:
   ```bash
   cargo run --bin cli -- export-airtable --target data/lmah.db
   ```

At this point the local database is up-to-date. Replicate it to GCS so the
deployed app can pick it up via litestream:

```bash
GOOGLE_APPLICATION_CREDENTIALS=key.json \
  litestream replicate --once data/lmah.db gs://lmah-db-replica/lmah-qa/v2/lmah.db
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

### Deployment

Experimented with Fly's Sprites.

Use a Nix Flake to try:

```
nix run github:jamiebrynes7/sprite-cli-nix
```

But transferring the file is harder than it seems.
