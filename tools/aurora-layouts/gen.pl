#!/usr/bin/perl
# Converts Aurora's peripheral layouts (github.com/Aurora-RGB/Online-Settings,
# kb_layouts/Extra Features/*.json) into crates/polychrome/src/devices/aurora_layouts.tsv:
#   id <TAB> category <TAB> device name <TAB> led name <TAB> x <TAB> y <TAB> w <TAB> h
# Positions are in key units (Aurora pixels / 30), the top-left LED at 0,0.
# Usage: perl gen.pl <folder with the json files> > aurora_layouts.tsv
use strict; use warnings; use JSON::PP;
my $dir = shift or die "folder?\n";
my %names = (
  '1led_headset' => ['Headsets', 'Headset, 1 LED (Aurora generic)'],
  '2led_headset' => ['Headsets', 'Headset, 2 LEDs (Aurora generic)'],
  '4led_headset' => ['Headsets', 'Headset, 4 LEDs (Aurora generic)'],
  '5led_headset' => ['Headsets', 'Headset, 5 LEDs (Aurora generic)'],
  'chroma' => ['Headsets', 'Chroma headset, 5 zones (Aurora generic)'],
  'generic_mousepad' => ['Mousemats', 'Mousepad, 15-LED edge (Aurora generic)'],
  '2zone_1logo_mousepad' => ['Mousemats', 'Mousepad, 2 zones + logo (Aurora generic)'],
  'razer_19_leds' => ['Mousemats', 'Mousepad, 19-LED edge (Aurora generic)'],
  'bloody_mp-50rs' => ['Mousemats', 'Bloody MP-50RS'],
  'steelseries_qck_2zone_features' => ['Mousemats', 'SteelSeries QcK Prism, 2 zones'],
  'steelseries_qck_prism_features' => ['Mousemats', 'SteelSeries QcK Prism, 12 zones'],
  'generic_peripheral' => ['Mice', 'Mouse, 1 zone (Aurora generic)'],
  'generic_openrgb_mouse' => ['Mice', 'Mouse, logo + scroll + sides (Aurora generic)'],
  'asus_pugio_features' => ['Mice', 'ASUS ROG Pugio'],
  'bloody_w60_features' => ['Mice', 'Bloody W60'],
  'clevo_touchpad_features' => ['Mice', 'Clevo laptop touchpad'],
  'corsair_katar_features' => ['Mice', 'Corsair Katar'],
  'corsair_m65_features' => ['Mice', 'Corsair M65'],
  'corsair_sabre_features' => ['Mice', 'Corsair Sabre'],
  'logitech_g102_features' => ['Mice', 'Logitech G102 / G203 Prodigy'],
  'logitech_g102_lightsync_features' => ['Mice', 'Logitech G102 / G203 Lightsync'],
  'logitech_g502_features' => ['Mice', 'Logitech G502'],
  'logitech_g900_features' => ['Mice', 'Logitech G900 / G903'],
  'omen_outpost_plus_photon_features' => ['Mousemats', 'HP OMEN Outpost + Photon'],
  'omen_photon_features' => ['Mice', 'HP OMEN Photon'],
  'omen_vector_essentials_features' => ['Mice', 'HP OMEN Vector Essentials'],
  'omen_vector_features' => ['Mice', 'HP OMEN Vector'],
  'razer_mamba_te_features' => ['Mice', 'Razer Mamba Tournament Edition'],
  'razer_naga_pro_features' => ['Mice', 'Razer Naga Pro'],
  'roccat_kone_pure_features' => ['Mice', 'ROCCAT Kone Pure'],
  'steelseries_rival_300_features' => ['Mice', 'SteelSeries Rival 300'],
  'steelseries_rival_300_hp_omen_edition_features' => ['Mice', 'SteelSeries Rival 300 HP OMEN'],
);
for my $id (sort keys %names) {
  my $f = "$dir/X_$id.json";
  next unless -f $f;
  local $/; open my $fh, '<', $f or die; my $t = <$fh>; close $fh;
  $t =~ s/^\xEF\xBB\xBF//;                    # BOM
  $t =~ s/,(\s*[\]\}])/$1/g;                  # trailing commas
  my $j = JSON::PP->new->relaxed->decode($t);
  my @k = grep { ($_->{tag} // -1) != -1 && ($_->{enabled} // 1) } @{$j->{grouped_keys}};
  next unless @k;
  my ($x0, $y0) = (1e9, 1e9);
  for (@k) { $x0 = $_->{margin_left} if $_->{margin_left} < $x0; $y0 = $_->{margin_top} if $_->{margin_top} < $y0; }
  my ($cat, $name) = @{$names{$id}};
  my $n = 0;
  for (@k) {
    $n++;
    my $v = $_->{visualName} // ''; $v =~ s/^\s+|\s+$//g; $v =~ s/\t/ /g;
    $v = "LED $n" if $v eq '';
    printf "%s\t%s\t%s\t%s\t%.2f\t%.2f\t%.2f\t%.2f\n", $id, $cat, $name, $v,
      ($_->{margin_left} - $x0) / 30, ($_->{margin_top} - $y0) / 30, $_->{width} / 30, $_->{height} / 30;
  }
}
