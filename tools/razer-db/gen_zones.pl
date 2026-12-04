# Usage: perl gen_zones.pl <zones.tsv from zones.pl> <daemon.tsv from daemon.pl> <razer_db.rs>
# Prints crates/polychrome/src/devices/razer_zones.rs: Razer devices OpenRazer
# lights as whole zones (logo, scroll wheel, backlight, sides or the whole
# device) rather than per LED. Devices already in razer_db.rs (per-LED
# frames) are left out.
use strict; use warnings;
my ($zones, $daemon, $db) = @ARGV;
my (%name, %file);
open my $d, '<', $daemon or die;
while (<$d>) { chomp; my @c = split /\t/; next if $name{$c[0]}; $name{$c[0]} = $c[3]; $file{$c[0]} = $c[1]; }
my %in_db;
open my $dbf, '<', $db or die;
while (<$dbf>) { $in_db{uc $1} = 1 if /pid:\s*0x([0-9A-Fa-f]+)/; }
my %zone = (logo => 'Logo', scroll => 'Scroll', backlight => 'Backlight', left => 'Left', right => 'Right', matrix => 'Whole');
my %cmd = (
  'razer_chroma_standard_set_led_state+razer_chroma_standard_set_led_rgb+razer_chroma_standard_set_led_effect' => 'StandardLed',
  'razer_chroma_standard_set_led_state+razer_chroma_standard_set_led_effect+razer_chroma_standard_set_led_rgb' => 'StandardLed',
  'razer_chroma_extended_matrix_effect_static' => 'Extended',
  'razer_chroma_mouse_extended_matrix_effect_static' => 'MouseExtended',
  'razer_chroma_standard_matrix_effect_static' => 'StandardMatrix',
);
print "// Generated from OpenRazer's driver and daemon (github.com/openrazer/openrazer)\n";
print "// by tools/razer-db/regen.sh: Razer devices lit as whole zones, with the\n";
print "// zones OpenRazer exposes and the static-colour command it sends. Facts\n";
print "// only; no OpenRazer code.\n\n";
print "use super::razer::{StaticCmd, Zone, ZoneEntry};\nuse chroma_types::ChromaKind;\n\n";
print "pub static ZONES: &[ZoneEntry] = &[\n";
open my $z, '<', $zones or die;
my %seen;
my @rows;
while (<$z>) { chomp; push @rows, [split /\t/]; }
for my $r (sort { hex($a->[0]) <=> hex($b->[0]) } @rows) {
  my ($pid, $drv, $zs, $calls, $tid) = @$r;
  next if $in_db{$pid} || $seen{$pid}++;
  my $c = $cmd{$calls} or next;
  my $n = $name{$pid} // next;
  my $f = $file{$pid} // '';
  my $kind = $f eq 'mouse' ? 'Mouse' : $f eq 'mouse_mat' ? 'Mousepad' : $f eq 'headsets' ? 'Headset'
           : $f eq 'keyboards' ? ($n =~ /Tartarus|Orbweaver|Nostromo/ ? 'Keypad' : 'Keyboard') : 'ChromaLink';
  my $zl = join(', ', map { "Zone::$zone{$_}" } split /,/, $zs);
  $n =~ s/"/\\"/g;
  printf "    ZoneEntry { pid: 0x%s, name: \"%s\", kind: ChromaKind::%s, zones: &[%s], cmd: StaticCmd::%s, tid: 0x%02X },\n",
    $pid, $n, $kind, $zl, $c, hex($tid eq '-' ? '0' : $tid);
}
print "];\n";
