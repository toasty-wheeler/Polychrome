use strict; use warnings;
my @rows;
for my $file (@ARGV) { open my $f, '<', $file or die; while (<$f>) { chomp; my @c = split /\t/; next unless $c[0] eq 'ok'; push @rows, \@c; } }
my %seen;
print "// Generated from OpenRazer's device data (github.com/openrazer/openrazer):\n";
print "// USB ids, names, LED matrix sizes, transaction ids and which command set\n";
print "// each device takes for per-LED frames. Facts only; no OpenRazer code.\n\n";
print "use super::razer::{DbEntry, Proto};\nuse chroma_types::ChromaKind;\n\n";
print "pub static DB: &[DbEntry] = &[\n";
for my $c (sort { hex($a->[1]) <=> hex($b->[1]) } @rows) {
  my (undef, $pid, $file, $class, $name, $r, $cols, undef, $frame, $effect) = @$c;
  next if $seen{$pid}++;
  my ($ffn, $fx, $ftid, $drv, $dm) = split /\|/, $frame;
  my ($efn) = split /\|/, ($effect // '');
  my $proto = $ffn =~ /custom_frame2/ ? 'ExtendedExact' : $ffn =~ /extended/ ? 'Extended' : $ffn =~ /one_row/ ? 'OneRow' : 'Standard';
  my $std = ($efn // '') =~ /standard/ ? 'true' : 'false';
  $std = 'true' if !$efn && $proto =~ /Standard|OneRow/;
  my $kind = $file eq 'mouse' ? 'Mouse' : $file eq 'mouse_mat' ? 'Mousepad' : $file eq 'headsets' ? 'Headset'
           : $file eq 'keyboards' ? ($name =~ /Tartarus|Orbweaver|Nostromo/ ? 'Keypad' : 'Keyboard') : 'ChromaLink';
  $name =~ s/"/\\"/g;
  printf "    DbEntry { pid: 0x%s, name: \"%s\", kind: ChromaKind::%s, rows: %d, cols: %d, tid: %s, proto: Proto::%s, std_effect: %s, driver_mode: %s },\n",
    $pid, $name, $kind, $r, $cols, lc($ftid) eq '-' ? '0' : sprintf('0x%02X', hex($ftid)), $proto, $std, ($dm // '') eq 'DM' ? 'true' : 'false';
}
print "];\n";
