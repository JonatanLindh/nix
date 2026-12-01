# The nightly SnapRAID sync. Skipped when nothing changed; refused when more
# than <max removed> files are gone since the last sync, which is more likely
# a failed or unmounted drive than deliberate (syncing would drop them from
# the parity). Usage: snapraid-sync-guarded <max removed>
max=$1

status=0
out=$(snapraid diff) || status=$?
case $status in
  0)
    echo "nothing changed since the last sync"
    exit 0
    ;;
  2) ;; # changes to sync
  *)
    echo "$out"
    exit "$status"
    ;;
esac

removed=$(awk '$2 == "removed" { print $1 }' <<<"$out")
if [ "${removed:-0}" -gt "$max" ]; then
  echo "$out"
  echo "$removed files removed since the last sync, more than $max: not syncing."
  echo "Check the drives are mounted and healthy, then run 'snapraid sync' yourself."
  exit 1
fi

exec snapraid sync
