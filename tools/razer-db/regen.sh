#!/bin/sh
# Regenerate crates/polychrome/src/devices/razer_db.rs from an OpenRazer checkout.
# Usage: tools/razer-db/regen.sh <path to openrazer clone>
set -e
O="$1"; H="$(dirname "$0")"; T="$(mktemp -d)"
perl "$H/extract.pl" "$O/driver" > "$T/switch.tsv"
perl "$H/daemon.pl" "$O/daemon/openrazer_daemon/hardware" > "$T/daemon.tsv"
awk -F'\t' 'NR==FNR { if ($3=="frame" && !($2 in fr)) { fr[$2]=$4"|"$5"|"$6"|"$1 } if ($3=="effect" && !($2 in ef)) ef[$2]=$4"|"$6; next }
  { k=$1; st = ($7=="True") ? ((k in fr) ? "ok" : "matrix-no-frame") : ((k in fr) ? "frame-no-matrix" : "none"); print st"\t"$0"\t"fr[k]"\t"ef[k] }' \
  "$T/switch.tsv" "$T/daemon.tsv" > "$T/joined.tsv"
grep "^matrix-no-frame" "$T/joined.tsv" | cut -f2,5 | sed 's/^/not in table (special frame handling): /' >&2 || true
perl "$H/gen.pl" "$T/joined.tsv" "$H/manual.tsv" > "$H/../../crates/polychrome/src/devices/razer_db.rs"
# Devices OpenRazer lights as whole zones (logo, scroll wheel, backlight…).
perl "$H/zones.pl" "$O/driver" > "$T/zones.tsv"
perl "$H/gen_zones.pl" "$T/zones.tsv" "$T/daemon.tsv" "$H/../../crates/polychrome/src/devices/razer_db.rs" > "$H/../../crates/polychrome/src/devices/razer_zones.rs"
rm -rf "$T"
