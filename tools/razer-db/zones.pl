# Usage: perl zones.pl <openrazer driver dir>
# For devices lit as whole zones (no per-LED matrix), prints one line per PID:
#   PID \t driver \t zones \t static-colour calls \t tid
# zones: the *_matrix_effect_static files OpenRazer creates for the PID
#   (logo, scroll, backlight, left, right, or "matrix" for the whole device);
# calls: the razer_chroma_* requests its static-colour write sends, "+"-joined
#   (the zone writer for zones, the whole-device writer for "matrix").
use strict; use warnings;
my $dir = shift;
my %pid;
for my $h (glob("$dir/*.h")) {
  open my $f, '<', $h or die; while (<$f>) { $pid{$1} = hex($2) if /#define\s+(USB_DEVICE_ID_RAZER_\w+)\s+0x([0-9A-Fa-f]+)/; }
}
sub hexpid { my $p = shift; defined $pid{$p} ? sprintf('%04X', $pid{$p}) : undef }

# Walk a function's switch: PID -> [calls joined, tid].
sub switch_calls {
  my ($l, $fn) = @_;
  my ($start) = grep { $l->[$_] =~ /^static ssize_t $fn\(/ } 0..$#$l;
  return {} unless defined $start;
  my (%out, @pending, @calls, $tid, $default);
  my $depth = 0;
  for my $i ($start..$#$l) {
    my $s = $l->[$i];
    $depth += () = $s =~ /\{/g; $depth -= () = $s =~ /\}/g;
    if ($s =~ /case\s+(USB_DEVICE_ID_RAZER_\w+)\s*:/) { @calls = (), $tid = undef unless @pending; }
    push @pending, $1 while $s =~ /case\s+(USB_DEVICE_ID_RAZER_\w+)\s*:/g;
    push @calls, $1 while $s =~ /request\s*=\s*(razer_chroma_\w+)\(/g;
    $tid = $1 if $s =~ /transaction_id\.id\s*=\s*(0x[0-9A-Fa-f]+)/;
    if ($s =~ /\bbreak\s*;/) {
      if (@pending && @calls) {
        for my $p (@pending) { my $h = hexpid($p) or next; $out{$h} = [join('+', @calls), $tid // '-']; }
      }
      @pending = (); @calls = (); $tid = undef;
    }
    last if $i > $start && $depth == 0 && $s =~ /^\}/;
  }
  \%out;
}

# Walk the probe function: PID -> { zone => 1 }.
sub probe_zones {
  my ($l, $fn) = @_;
  my ($start) = grep { $l->[$_] =~ /^static int $fn\(/ } 0..$#$l;
  return {} unless defined $start;
  my (%out, @pending, $after_create);
  my $depth = 0;
  for my $i ($start..$#$l) {
    my $s = $l->[$i];
    $depth += () = $s =~ /\{/g; $depth -= () = $s =~ /\}/g;
    if ($s =~ /case\s+(USB_DEVICE_ID_RAZER_\w+)\s*:/) { @pending = () if $after_create; $after_create = 0; }
    push @pending, $1 while $s =~ /case\s+(USB_DEVICE_ID_RAZER_\w+)\s*:/g;
    if ($s =~ /dev_attr_(\w*?)_?matrix_effect_static\b/) {
      my $z = $1 eq '' ? 'matrix' : $1;
      for my $p (@pending) { my $h = hexpid($p) or next; $out{$h}{$z} = 1; }
      $after_create = 1;
    }
    if ($s =~ /\bbreak\s*;/) { @pending = (); $after_create = 0; }
    last if $i > $start && $depth == 0 && $s =~ /^\}/;
  }
  \%out;
}

for my $drv (qw(mouse kbd accessory)) {
  my $c = "$dir/razer${drv}_driver.c";
  open my $f, '<', $c or die; my @l = <$f>; close $f;
  my $zones = probe_zones(\@l, "razer_${drv}_probe");
  my $zone_calls = switch_calls(\@l, 'razer_attr_write_matrix_effect_static_common');
  my $whole_calls = switch_calls(\@l, 'razer_attr_write_matrix_effect_static');
  for my $p (sort keys %$zones) {
    my @z = grep { $_ ne 'charging' && $_ ne 'fast_charging' && $_ ne 'fully_charged' } sort keys %{$zones->{$p}};
    next unless @z;
    my $whole = grep { $_ eq 'matrix' } @z;
    my $calls = $whole ? $whole_calls->{$p} : $zone_calls->{$p};
    next unless $calls;
    @z = ('matrix') if $whole;
    print join("\t", $p, $drv, join(',', @z), @$calls), "\n";
  }
}
