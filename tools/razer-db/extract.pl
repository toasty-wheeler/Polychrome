# Usage: perl extract.pl <openrazer driver dir>
# Prints: PID \t func-kind \t fn \t extra \t tid   for custom frame / effect custom switches.
use strict; use warnings;
my $dir = shift;
my %pid;
for my $h (glob("$dir/*.h")) {
  open my $f, '<', $h or die; while (<$f>) { $pid{$1} = hex($2) if /#define\s+(USB_DEVICE_ID_RAZER_\w+)\s+0x([0-9A-Fa-f]+)/; }
}
for my $c (map { "$dir/razer${_}_driver.c" } qw(kbd mouse accessory)) {
  open my $f, '<', $c or die; my @l = <$f>; close $f;
  (my $drv = $c) =~ s/.*razer(\w+)_driver\.c/$1/;
  for my $fn ('razer_attr_write_matrix_custom_frame', 'razer_attr_write_matrix_effect_custom') {
    my ($start) = grep { $l[$_] =~ /^static ssize_t $fn\(/ } 0..$#l;
    next unless defined $start;
    my $depth = 0; my @pending; my ($call, $extra, $tid) = ('', '', '');
    for my $i ($start..$#l) {
      my $s = $l[$i];
      $depth += () = $s =~ /\{/g; $depth -= () = $s =~ /\}/g;
      push @pending, $1 while $s =~ /case\s+(USB_DEVICE_ID_RAZER_\w+)\s*:/g;
      push @pending, 'DEFAULT' if $s =~ /\bdefault\s*:/;
      if ($s =~ /request\s*=\s*(razer_chroma_\w+)\((.*)\);/) { $call = $1; $extra = $2; }
      $tid = $1 if $s =~ /transaction_id\.id\s*=\s*(0x[0-9A-Fa-f]+)/;
      if ($s =~ /\bbreak\s*;/ || $s =~ /\breturn\b/) {
        if (@pending && $call) {
          $extra =~ s/\s+//g;
          for my $p (@pending) {
            my $v = $p eq 'DEFAULT' ? 'DEFAULT' : (defined $pid{$p} ? sprintf('%04X', $pid{$p}) : "?$p");
            my $kind = $fn =~ /custom_frame/ ? 'frame' : 'effect';
            print join("\t", $drv, $v, $kind, $call, $extra, $tid || '-', $p), "\n";
          }
        }
        @pending = (); ($call, $extra, $tid) = ('', '', '') if $s =~ /\bbreak\s*;/;
      }
      last if $i > $start && $depth == 0 && $s =~ /^\}/;
    }
  }
}
