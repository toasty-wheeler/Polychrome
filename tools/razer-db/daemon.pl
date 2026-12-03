# Usage: perl daemon.pl <hardware dir>  ->  PID \t file \t class \t name \t rows \t cols \t has_matrix
# Follows class inheritance for MATRIX_DIMS / HAS_MATRIX.
use strict; use warnings;
my $dir = shift;
my (%cls, @order);
for my $file (qw(keyboards mouse mouse_mat accessory core headsets monitor)) {
  open my $f, '<', "$dir/$file.py" or next; my @l = <$f>; close $f;
  my $cur;
  for my $s (@l) {
    if ($s =~ /^class (\w+)\((\w+)/) { $cur = $1; $cls{$cur} = { parent => $2, file => $file }; push @order, $cur; next; }
    next unless $cur;
    my $c = $cls{$cur};
    if (!defined $c->{name} && $s =~ /Class for the (Razer .+?)\s*$/) { ($c->{name} = $1) =~ s/\.$//; }
    $c->{pid} = hex($1) if $s =~ /^\s+USB_PID\s*=\s*0x([0-9A-Fa-f]+)/;
    @$c{qw(rows cols)} = ($1, $2) if $s =~ /^\s+MATRIX_DIMS\s*=\s*\[\s*(\d+)\s*,\s*(\d+)\s*\]/;
    $c->{matrix} = $1 if $s =~ /^\s+HAS_MATRIX\s*=\s*(True|False)/;
  }
}
sub get { my ($n, $k) = @_; for (my $i = 0; $n && $cls{$n} && $i < 10; $i++) { return $cls{$n}{$k} if defined $cls{$n}{$k}; $n = $cls{$n}{parent}; } undef }
for my $n (@order) {
  my $c = $cls{$n}; next unless defined $c->{pid};
  print join("\t", sprintf('%04X', $c->{pid}), $c->{file}, $n, $c->{name} // $n, get($n, 'rows') // 0, get($n, 'cols') // 0, get($n, 'matrix') // 'False'), "\n";
}
