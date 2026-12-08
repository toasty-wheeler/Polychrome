#!/usr/bin/perl
# Converts Aurora's keyboard layouts (github.com/Aurora-RGB/Online-Settings,
# kb_layouts/*.json + kb_layouts/Extra Features/*.json, on top of Aurora's
# "Plain Keyboard/layout.us.json" from github.com/Aurora-RGB/Aurora) into
# crates/polychrome/src/devices/aurora_keyboards.tsv:
#   id <TAB> device name <TAB> Aurora key id <TAB> label <TAB> x <TAB> y <TAB> w <TAB> h
# Positions are in key units (Aurora's 37 px key pitch), Esc at 0,0.
# Only positions and key ids are taken; none of Aurora's images.
#
# Placement follows Aurora's own rules: the US board, then the model's key
# changes and removals, then each extra-feature group added at its corner
# (with Aurora's shifting of absolute keys), then keys flowed row by row.
#
# Usage: perl gen_keyboards.pl <layout.us.json> <kb_layouts folder> > aurora_keyboards.tsv
#        (the folder holds the model files and an "Extra Features" folder)
use strict; use warnings; use JSON::PP;

my ($base_file, $dir) = @ARGV;
die "usage: gen_keyboards.pl layout.us.json kb_layouts_folder\n" unless $dir;

my %names = (
  'Uniwill2ND_35X_1' => 'Uniwill 2ND 35X laptop (with numpad)',
  'Uniwill2ND_35X_2' => 'Uniwill 2ND 35X laptop',
  'Uniwill2P1_550_BR' => 'Uniwill 2P1 550 laptop (BR)',
  'Uniwill2P1_550_JP' => 'Uniwill 2P1 550 laptop (JP)',
  'Uniwill2P1_550_UK' => 'Uniwill 2P1 550 laptop (UK)',
  'Uniwill2P1_550_US' => 'Uniwill 2P1 550 laptop (US)',
  'Uniwill2P2_650_BR' => 'Uniwill 2P2 650 laptop (BR)',
  'Uniwill2P2_650_JP' => 'Uniwill 2P2 650 laptop (JP)',
  'Uniwill2P2_650_UK' => 'Uniwill 2P2 650 laptop (UK)',
  'Uniwill2P2_650_US' => 'Uniwill 2P2 650 laptop (US)',
  'asus_strix_flare' => 'ASUS ROG Strix Flare',
  'asus_strix_scope' => 'ASUS ROG Strix Scope',
  'bloody_full' => 'Bloody keyboard (full size)',
  'clevo_3_zone' => 'Clevo laptop, 3 zones',
  'cooler_master_sk650' => 'Cooler Master SK650',
  'corsair_k100' => 'Corsair K100',
  'corsair_k65' => 'Corsair K65',
  'corsair_k68' => 'Corsair K68',
  'corsair_k70' => 'Corsair K70',
  'corsair_k70_mk2' => 'Corsair K70 MK.2',
  'corsair_k70_pro' => 'Corsair K70 PRO',
  'corsair_k95' => 'Corsair K95',
  'corsair_k95_platinum' => 'Corsair K95 Platinum',
  'corsair_sabre' => 'Corsair keyboard + Sabre layout',
  'corsair_strafe' => 'Corsair Strafe',
  'corsair_strafe_mk2' => 'Corsair Strafe MK.2',
  'drevo_blademaster' => 'Drevo BladeMaster',
  'ducky_one_2_rgb_tkl' => 'Ducky One 2 RGB TKL',
  'ducky_shine_7' => 'Ducky Shine 7',
  'generic_60_percent' => 'Keyboard, 60% (Aurora generic)',
  'generic_laptop' => 'Laptop keyboard (Aurora generic)',
  'generic_laptop_numpad' => 'Laptop keyboard with numpad (Aurora generic)',
  'hyperx_alloy_elite_rgb' => 'HyperX Alloy Elite RGB',
  'keychron_q1_knob_ansi' => 'Keychron Q1 (knob, ANSI)',
  'logitech_g213' => 'Logitech G213',
  'logitech_g410' => 'Logitech G410',
  'logitech_g513' => 'Logitech G513',
  'logitech_g810' => 'Logitech G810',
  'logitech_g815' => 'Logitech G815',
  'logitech_g910' => 'Logitech G910',
  'logitech_g915' => 'Logitech G915',
  'logitech_gpro' => 'Logitech G PRO',
  'masterkeys_mk730' => 'Cooler Master MasterKeys MK730',
  'masterkeys_mk750' => 'Cooler Master MasterKeys MK750',
  'masterkeys_pro_l' => 'Cooler Master MasterKeys Pro L',
  'masterkeys_pro_s' => 'Cooler Master MasterKeys Pro S',
  'msi_gp66_us' => 'MSI GP66 laptop (US)',
  'omen_four_zone' => 'HP OMEN laptop, 4 zones',
  'omen_sequencer' => 'HP OMEN Sequencer',
  'razer_blackwidow' => 'Razer BlackWidow',
  'razer_blackwidow_te' => 'Razer BlackWidow Tournament Edition',
  'razer_blackwidow_v3_tkl' => 'Razer BlackWidow V3 TKL',
  'razer_blackwidow_x' => 'Razer BlackWidow X',
  'razer_blade' => 'Razer Blade laptop',
  'roccat_ryos' => 'ROCCAT Ryos',
  'roccat_vulcan_tkl' => 'ROCCAT Vulcan TKL',
  'soundblasterx_vanguardk08' => 'Sound BlasterX Vanguard K08',
  'steelseries_apex_m750' => 'SteelSeries Apex M750',
  'steelseries_apex_m750_tkl' => 'SteelSeries Apex M750 TKL',
  'steelseries_apex_m800' => 'SteelSeries Apex M800',
  'wooting_one' => 'Wooting One',
  'wooting_two' => 'Wooting Two',
);

sub load {
  my $f = shift;
  local $/; open my $fh, '<:raw', $f or die "$f: $!"; my $t = <$fh>; close $fh;
  $t =~ s/^\xEF\xBB\xBF//;
  $t =~ s/,(\s*[\]\}])/$1/g;
  return JSON::PP->new->utf8->relaxed->decode($t);
}

# Field defaults as in Aurora's KeyboardKey.
sub key {
  my %k = %{$_[0]};
  $k{tag} //= 0; $k{margin_left} //= 0; $k{margin_top} //= 0;
  $k{width} //= 30; $k{height} //= 30;
  $k{enabled} = 1 unless defined $k{enabled};
  $k{line_break} = 0 unless defined $k{line_break};
  $k{absolute_location} = 0 unless defined $k{absolute_location};
  $k{z_index} //= 0;
  return \%k;
}
sub t { my $v = shift; ref $v ? ($$v ? 1 : 0) : ($v ? 1 : 0) }

# Region of a flowed key list (Aurora's Clear / RemoveKeys).
sub flow_region {
  my ($keys) = @_;
  my ($lw, $lh, $cw, $ch) = (0, 0, 0, 0);
  for my $k (@$keys) {
    $cw += $k->{width} + $k->{margin_left} if $k->{width} + $k->{margin_left} > 0;
    $ch += $k->{margin_top} if $k->{margin_top} > 0;
    $lw = $cw if $lw < $cw;
    if (t($k->{line_break})) { $ch += 37; $cw = 0; }
    $lh = $ch if $lh < $ch;
  }
  return ($lw, $lh);
}

my $base = load($base_file)->{keys};
my $out = '';
for my $id (sort keys %names) {
  my $f = "$dir/$id.json";
  next unless -f $f;
  my $cfg = load($f);
  my @keys = map { key($_) } @$base;
  # Key changes (matched on the original key ids), then removals.
  my $mods = $cfg->{key_modifications} || {};
  my @hit = map { [$_, $mods->{$_->{tag}}] } grep { exists $mods->{$_->{tag}} } @keys;
  for (@hit) {
    my ($k, $m) = @$_;
    for my $field (keys %$m) { $k->{$field} = $m->{$field} if defined $m->{$field}; }
  }
  my %rm = map { $_ => 1 } @{$cfg->{keys_to_remove} || []};
  @keys = grep { !$rm{$_->{tag}} } @keys;
  my ($rw, $rh) = flow_region(\@keys);
  for my $feat (@{$cfg->{included_features} || []}) {
    my $ff = "$dir/Extra Features/$feat";
    $ff .= '.json' if !-f $ff && -f "$ff.json";
    next unless -f $ff;
    my $fc = eval { load($ff) } or do { warn "skipping $feat: unreadable
"; next };
    my $region = $fc->{origin_region} // 1;
    my ($lx, $ly) = (0, 0);
    $lx = $rw if $region == 2 || $region == 4;
    $ly = $rh if $region == 3 || $region == 4;
    my ($aw, $ah) = (0, 0);
    for my $k (map { key($_) } @{$fc->{grouped_keys} || []}) {
      $k->{margin_left} += $lx; $k->{margin_top} += $ly;
      push @keys, $k;
      if ($k->{width} + $k->{margin_left} > $rw) { $rw = $k->{width} + $k->{margin_left}; }
      elsif ($k->{margin_left} + $aw < 0) { $aw = -$k->{margin_left}; $rw -= $k->{margin_left}; }
      if ($k->{height} + $k->{margin_top} > $rh) { $rh = $k->{height} + $k->{margin_top}; }
      elsif ($k->{margin_top} + $ah < 0) { $ah = -$k->{margin_top}; $rh -= $k->{margin_top}; }
    }
    # Aurora's NormalizeKeys: shift so no absolute key sits left of / above 0.
    my ($xc, $yc) = (0, 0);
    for my $k (grep { t($_->{absolute_location}) } @keys) {
      $xc = $k->{margin_left} if $k->{margin_left} < $xc;
      $yc = $k->{margin_top} if $k->{margin_top} < $yc;
    }
    $keys[0]{margin_top} -= $yc;
    my $prev_lb = 1;
    for my $k (@keys) {
      if (t($k->{absolute_location})) { $k->{margin_top} -= $yc; $k->{margin_left} -= $xc; }
      else {
        $k->{margin_left} -= $xc if $prev_lb && !t($k->{line_break});
        $prev_lb = t($k->{line_break});
      }
    }
  }
  # Final positions, in Aurora's drawing order (by z-index, stable).
  my $i = 0;
  my @ordered = map { $_->[1] } sort { $a->[0] <=> $b->[0] || $a->[2] <=> $b->[2] } map { [$_->{z_index}, $_, $i++] } @keys;
  my ($cw, $ch) = (0, 0);
  my @placed;
  for my $k (@ordered) {
    my ($x, $y) = t($k->{absolute_location}) ? ($k->{margin_left}, $k->{margin_top}) : ($cw + $k->{margin_left}, $ch + $k->{margin_top});
    push @placed, [$k, $x, $y] if $k->{tag} > 0 && t($k->{enabled});
    next if t($k->{absolute_location});
    $cw += $k->{width} + $k->{margin_left} if $k->{width} + $k->{margin_left} > 0;
    $ch += $k->{margin_top} if $k->{margin_top} > 0;
    if (t($k->{line_break})) { $ch += 37; $cw = 0; }
  }
  next unless @placed;
  my ($esc) = grep { $_->[0]{tag} == 1 } @placed;
  my ($x0, $y0) = $esc ? ($esc->[1], $esc->[2]) : (1e9, 1e9);
  unless ($esc) { for (@placed) { $x0 = $_->[1] if $_->[1] < $x0; $y0 = $_->[2] if $_->[2] < $y0; } }
  my %seen;
  for (@placed) {
    my ($k, $x, $y) = @$_;
    next if $seen{$k->{tag}}++;   # one LED per key id
    my $v = $k->{visualName} // ''; $v =~ s/[\r\n\t]+/ /g; $v =~ s/^\s+|\s+$//g;
    $out .= sprintf "%s\t%s\t%d\t%s\t%.3f\t%.3f\t%.3f\t%.3f\n", $id, $names{$id}, $k->{tag}, $v,
      ($x - $x0) / 37, ($y - $y0) / 37, ($k->{width} + 7) / 37, ($k->{height} + 7) / 37;
  }
}
binmode STDOUT, ':utf8';
print $out;
