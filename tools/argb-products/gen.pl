#!/usr/bin/perl
# Builds crates/polychrome/src/devices/argb_products.tsv: products people
# plug into an ARGB header, with their LED count. Only facts are kept
# (vendor, name, kind, LED count); Polychrome draws each one with its own
# ring or strip geometry.
#
# Source: data/builtin-led-mappings.json from Nexus
# (github.com/hello-nexus/nexus-service).
#
#   perl tools/argb-products/gen.pl <builtin-led-mappings.json> > crates/polychrome/src/devices/argb_products.tsv
use strict;
use warnings;
use JSON::PP;

local $/;
open my $f, '<', $ARGV[0] or die "usage: gen.pl <builtin-led-mappings.json>\n";
my $j = decode_json(<$f>);
my %ring = map { $_ => 1 } ('Fan', 'AIO', 'Water Block', 'Heatsink', 'Cooler');
my %vendor = (lc 'ARCTIC' => 'ARCTIC', lc 'Fractal' => 'Fractal Design', 'lianli' => 'Lian Li',
              'coolermaster' => 'Cooler Master', 'thermaltake' => 'Thermaltake', 'inter tech' => 'Inter-Tech');
my (%seen, @rows);
# Hand-added products: extra.tsv next to this script (vendor, name,
# ring|strip, LEDs per unit), for products the source lacks.
(my $extra = __FILE__) =~ s{[^\\/]*$}{extra.tsv};
if (open my $x, '<', $extra) {
    for my $l (split /\r?\n/, <$x>) {
        next if $l =~ /^#/ || $l !~ /\S/;
        my @f = split /\t/, $l;
        push @rows, [@f] unless $seen{ lc $f[1] }++;
    }
}
for my $m (@{ $j->{mappings} }) {
    next if $m->{type} eq 'custom';
    my $a = $m->{artifact};
    my $leds = 0;
    $leds += $_->{ledCount} for @{ $a->{zones} };
    next unless $leds > 0;
    my $v = $a->{device}{match}{vendorHint} // 'Other';
    $v = $vendor{ lc $v } // $v;
    my $name = $a->{name};
    $name =~ s/\s+/ /g;
    next if $seen{ lc $name }++;
    push @rows, [$v, $name, $ring{ $m->{type} } ? 'ring' : 'strip', $leds];
}
binmode STDOUT;
print join("\t", @$_), "\n" for sort { lc $a->[0] cmp lc $b->[0] or lc $a->[1] cmp lc $b->[1] } @rows;
