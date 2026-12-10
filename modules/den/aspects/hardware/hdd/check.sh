# Vet spinning drives before they're used (all of them, or those given as
# /dev paths): their /dev/disk/by-id names (for the host's `hdds`), sector
# format and SMART. Changes nothing; prints the commands that would fix or
# test a drive further. Usage: sudo hdd-check [/dev/sdX ...]

if [ "$#" -gt 0 ]; then
  drives=("$@")
else
  mapfile -t drives < <(lsblk -dnpo PATH,ROTA,TYPE | awk '$2 == 1 && $3 == "disk" { print $1 }')
fi
if [ "${#drives[@]}" -eq 0 ]; then
  echo "no spinning drives found"
  exit 1
fi

bad=0
for dev in "${drives[@]}"; do
  problems=()
  echo "== $dev"

  # The stable names, without partitions; scsi-/wwn- names survive a move
  # to another port or controller
  for link in /dev/disk/by-id/*; do
    case $link in *-part[0-9]*) continue ;; esac
    if [ "$(readlink -f "$link")" = "$dev" ]; then echo "   by-id: ${link#/dev/disk/by-id/}"; fi
  done

  # Sector format: drives from storage arrays often have 520- or 528-byte
  # sectors or protection information on, and must be reformatted first
  cap=$(sg_readcap --long "$dev" 2>&1) || problems+=("sg_readcap failed")
  size=$(grep -oE 'Logical block length=[0-9]+' <<<"$cap" | grep -oE '[0-9]+$' || true)
  prot=$(grep -o 'prot_en=[0-9]' <<<"$cap" | cut -d= -f2 || true)
  echo "   logical block: ${size:-?} bytes, protection: ${prot:-?}"
  if [ -n "$size" ] && [ "$size" != 512 ] && [ "$size" != 4096 ]; then
    problems+=("$size-byte sectors")
  fi
  if [ "${prot:-0}" != 0 ]; then problems+=("protection information on"); fi

  # SMART. SAS reports a grown defect list and error counters, SATA attributes
  # smartctl's exit status is a bit mask of what it found, read below instead
  smart=$(smartctl -x "$dev" 2>&1 || true)
  health=$(grep -E 'SMART Health Status:|SMART overall-health' <<<"$smart" | sed 's/.*: *//' || true)
  echo "   health: ${health:-?}"
  if [ -n "$health" ] && [ "$health" != OK ] && [ "$health" != PASSED ]; then
    problems+=("health $health")
  fi

  value() { grep -m1 -E "$1" <<<"$smart" | grep -oE '[0-9]+([.][0-9]+)?' | tail -1 || true; }
  hours=$(value 'number of hours powered up|Accumulated power on time|Power_On_Hours')
  cycles=$(value 'Accumulated start-stop cycles|Start_Stop_Count')
  defects=$(value 'Elements in grown defect list|Reallocated_Sector_Ct')
  pending=$(value 'Current_Pending_Sector')
  echo "   power-on hours: ${hours:-?}, start-stop cycles: ${cycles:-?}"
  echo "   grown defects / reallocated: ${defects:-?}${pending:+, pending: $pending}"
  if [ "${defects:-0}" != 0 ]; then problems+=("$defects grown defects"); fi
  if [ "${pending:-0}" != 0 ]; then problems+=("$pending pending sectors"); fi

  # SAS: the last column of the read/write/verify rows is uncorrected errors
  uncorrected=$(awk '/^(read|write|verify):/ { n += $NF; found = 1 } END { if (found) print n }' <<<"$smart")
  if [ -n "$uncorrected" ]; then
    echo "   uncorrected errors: $uncorrected"
    if [ "$uncorrected" != 0 ]; then problems+=("$uncorrected uncorrected errors"); fi
  fi

  if [ "${#problems[@]}" -eq 0 ]; then
    echo "   ok"
  else
    bad=1
    printf '   PROBLEM: %s\n' "${problems[@]}"
  fi
  echo
done

cat <<'EOF'
Next, per drive (each erases it; run them in parallel, in tmux):
  wrong sector size or protection on (hours; size 512 or 4096):
    sg_format --format --size=4096 --fmtpinfo=0 /dev/sdX
  then a long self-test (~8 h for 4 TB; see: smartctl -l selftest /dev/sdX):
    smartctl -t long /dev/sdX
  and/or a full write-and-verify pass (about a day per pattern for 4 TB):
    badblocks -wsv -b 4096 -t 0 /dev/sdX
Run hdd-check again afterwards: new grown defects mean the drive goes back.
EOF
exit "$bad"
