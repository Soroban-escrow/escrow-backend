#!/usr/bin/env bash
# Backup restore drill (#20):
# Proves a PostgreSQL dump restores into a working, consistent SkillEscrow system.
# Requires: pg_dump (or pg_restore), psql, createdb/dropdb, and the escrowd binary.
set -euo pipefail

DUMP_FILE=""
SOURCE_URL="${DATABASE_URL:-}"
ADMIN_URL="${RESTORE_ADMIN_URL:-postgres://postgres:postgres@127.0.0.1:5432/postgres}"
SCRATCH_DB="escrow_restore_drill_$$"
ESCROWD_BIN="${ESCROWD_BIN:-escrowd}"
KEEP_SCRATCH=0

usage() {
  cat <<'EOF'
Usage: scripts/restore-drill.sh [--dump <path>] [--source-url <url>] [--admin-url <url>] [--escrowd <bin>] [--keep]
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --dump) DUMP_FILE="${2:?missing --dump path}"; shift 2 ;;
    --source-url) SOURCE_URL="${2:?missing --source-url}"; shift 2 ;;
    --admin-url) ADMIN_URL="${2:?missing --admin-url}"; shift 2 ;;
    --escrowd) ESCROWD_BIN="${2:?missing --escrowd}"; shift 2 ;;
    --keep) KEEP_SCRATCH=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown argument: $1" >&2; usage; exit 2 ;;
  esac
done

start_ts=$(date +%s)
TMP_DUMP=""
cleanup() {
  if [[ -n "$TMP_DUMP" && -f "$TMP_DUMP" ]]; then
    rm -f "$TMP_DUMP"
  fi
  if [[ "$KEEP_SCRATCH" -eq 0 ]]; then
    psql "$ADMIN_URL" -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS \"$SCRATCH_DB\" WITH (FORCE);" >/dev/null 2>&1 || true
  fi
}
trap cleanup EXIT

if [[ -z "$DUMP_FILE" ]]; then
  if [[ -z "$SOURCE_URL" ]]; then
    echo "ERROR: provide --dump <path> or set DATABASE_URL to create a live dump." >&2
    exit 2
  fi
  TMP_DUMP="$(mktemp /tmp/escrow-drill-XXXXXX.sql)"
  DUMP_FILE="$TMP_DUMP"
  echo "[1/6] Creating dump from source database..."
  pg_dump "$SOURCE_URL" --no-owner --no-privileges > "$DUMP_FILE"
fi

if [[ ! -s "$DUMP_FILE" ]]; then
  echo "ERROR: dump file '$DUMP_FILE' is missing or empty." >&2
  exit 1
fi

echo "[1/6] Restoring dump into fresh scratch database '$SCRATCH_DB'..."
t_restore_start=$(date +%s)
psql "$ADMIN_URL" -v ON_ERROR_STOP=1 -c "CREATE DATABASE \"$SCRATCH_DB\";" >/dev/null
SCRATCH_URL="${ADMIN_URL%/*}/$SCRATCH_DB"
if head -c 5 "$DUMP_FILE" | grep -q "^PGDMP"; then
  pg_restore --dbname="$SCRATCH_URL" --no-owner --no-privileges --exit-on-error "$DUMP_FILE"
else
  psql "$SCRATCH_URL" -v ON_ERROR_STOP=1 -f "$DUMP_FILE" >/dev/null
fi
t_restore_end=$(date +%s)

echo "[2/6] Verifying core tables and applying forward migrations..."
for tbl in bounties users payouts disputes audit_log; do
  exists=$(psql "$SCRATCH_URL" -tAc "SELECT to_regclass('public.$tbl') IS NOT NULL;")
  if [[ "$exists" != "t" ]]; then
    echo "ERROR: restored dump is missing core table '$tbl' (corrupted or incomplete dump)." >&2
    exit 1
  fi
done
DATABASE_URL="$SCRATCH_URL" "$ESCROWD_BIN" migrate

echo "[3/6] Running escrowd doctor against restored database..."
DATABASE_URL="$SCRATCH_URL" "$ESCROWD_BIN" doctor

echo "[4/6] Running read-only chain comparison (reconcile --dry-run)..."
DATABASE_URL="$SCRATCH_URL" "$ESCROWD_BIN" reconcile --dry-run || {
  echo "ERROR: read-only chain reconciliation failed." >&2
  exit 1
}

echo "[5/6] Checking integrity constraints and core table row counts..."
psql "$SCRATCH_URL" -v ON_ERROR_STOP=1 -c "
  SELECT 'bounties' AS table_name, count(*) AS rows FROM bounties
  UNION ALL SELECT 'users', count(*) FROM users
  UNION ALL SELECT 'payouts', count(*) FROM payouts
  UNION ALL SELECT 'disputes', count(*) FROM disputes
  UNION ALL SELECT 'audit_log', count(*) FROM audit_log;
"

end_ts=$(date +%s)
echo "[6/6] Restore drill PASSED"
echo "----------------------------------------"
echo "Scratch DB:    $SCRATCH_DB"
echo "Restore time:  $((t_restore_end - t_restore_start))s"
echo "Total time:    $((end_ts - start_ts))s"
echo "----------------------------------------"
