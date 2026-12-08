#!/usr/bin/env perl
# Regenerate crates/polychrome/src/devices/openrgb_detectors.tsv.
#
# Lists every USB HID detector in an OpenRGB source tree for the vendors
# Polychrome also drives itself (Razer, ASUS Aura, NZXT, Gravastar), as
# "detector name <TAB> vid <TAB> pid". Polychrome turns off a detector in
# its bundled OpenRGB only when it drives every id the detector covers, and
# leaves the rest to OpenRGB.
#
# Usage: perl gen.pl <OpenRGB source dir> > crates/polychrome/src/devices/openrgb_detectors.tsv
# (use the source of the exact OpenRGB build package.ps1 downloads).
use strict; use warnings; use File::Find;
my $root = shift or die "usage: gen.pl <OpenRGB source dir>\n";
my %vendors = map { $_ => 1 } (0x1532, 0x0B05, 0x1E71, 0x3554);

my %texts;
find({ no_chdir => 1, wanted => sub {
    return if $File::Find::name =~ m{/\.git};
    return unless /\.(h|cpp|hpp)$/;
    open my $fh, '<', $File::Find::name or return; local $/; my $t = <$fh>; close $fh;
    $t =~ s{/\*.*?\*/}{}gs; $t =~ s{//[^\n]*}{}g;
    $texts{$File::Find::name} = $t;
}}, $root);

my %defines;
for my $t (values %texts) {
    while ($t =~ /^\s*#define\s+(\w+)\s+(\(?\s*0x[0-9A-Fa-f]+\s*\)?|\w+)\s*$/mg) {
        my ($k, $v) = ($1, $2); $v =~ s/[()\s]//g; $defines{$k} //= $v;
    }
}
sub value {
    my ($tok, $depth) = @_; $depth //= 0;
    $tok =~ s/^[\s()]+|[\s()]+$//g;
    return hex $tok if $tok =~ /^0x[0-9A-Fa-f]+$/;
    return $tok + 0 if $tok =~ /^\d+$/;
    return value($defines{$tok}, $depth + 1) if exists $defines{$tok} && $depth < 6;
    return undef;
}

my %rows;
for my $path (keys %texts) {
    next unless $path =~ m{/Controllers/};
    my $t = $texts{$path};
    while ($t =~ /\b(REGISTER_\w*HID\w*DETECTOR\w*)\s*\(([^;]*?)\)\s*;/gs) {
        my $a = $2;
        my ($name) = $a =~ /^\s*"([^"]*)"/ or next;
        my @args = map { s/^\s+|\s+$//gr } split /,/, $a;
        next if @args < 4;
        my ($vid, $pid) = (value($args[2]), value($args[3]));
        next unless defined $vid && defined $pid && $vendors{$vid};
        $rows{sprintf "%s\t%04X\t%04X", $name, $vid, $pid} = 1;
    }
}
print "$_\n" for sort keys %rows;
