#!/usr/bin/env bash
# Build tests/fixtures/test.db: a copy of a real database stripped of all
# customer data. Keeps products, product types, product images, site dress
# ordering and config (clauses, formulas, event types, seamstresses).
#
# Usage: tests/fixtures/make_test_db.sh [source.db]   (default: data/lmah.db)
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
src="${1:-$root/data/lmah.db}"
out="$root/tests/fixtures/test.db"
tmp="$(mktemp -d)/test.db"

# .backup gives a consistent snapshot even while the server has the db open.
sqlite3 "$src" ".backup '$tmp'"

sqlite3 "$tmp" <<'SQL'
PRAGMA foreign_keys = OFF;
BEGIN;
DELETE FROM statuts;
DELETE FROM payments;
DELETE FROM refunds;
DELETE FROM facture_items;
DELETE FROM factures;
DELETE FROM events;
DELETE FROM clients;
DELETE FROM users;
DELETE FROM airtable_mapping;
DELETE FROM sqlite_sequence
 WHERE name IN ('statuts','payments','refunds','facture_items','factures',
                'events','clients','users','airtable_mapping');
COMMIT;
PRAGMA journal_mode = DELETE;
VACUUM;
SQL

mv "$tmp" "$out"
echo "wrote $out"
