#!/usr/bin/env perl
# Regenerate crates/polychrome/src/devices/openrgb_catalogue.tsv: every device
# OpenRGB's detectors name, with the New virtual device category it goes in.
#
# The category comes from, in order: a name fix below, the device tables that
# give a type next to a name, the one device type a controller folder uses,
# then name keywords. Only device names are read from OpenRGB (no code).
#
# Usage: perl gen.pl <OpenRGB source dir> > crates/polychrome/src/devices/openrgb_catalogue.tsv
# (use the source of the exact OpenRGB release package.ps1 downloads).
# Names it had to guess go to stderr.
use strict; use warnings; use File::Find;
my $root = shift or die "root";
my (%dirtypes, %paired, @rows);
find({ no_chdir => 1, wanted => sub {
    return unless /\.(cpp|h)$/;
    my $f = $File::Find::name;
    my ($dir) = $f =~ m{Controllers/([^/]+)/} or return;
    open my $fh, '<', $f or return; local $/; my $t = <$fh>; close $fh;
    $t =~ s{/\*.*?\*/}{}gs; $t =~ s{//[^\n]*}{}g;
    $dirtypes{$dir}{$1}++ while $t =~ /\b(DEVICE_TYPE_[A-Z_]+)/g;
    # Device tables: { ..., "Name", ..., DEVICE_TYPE_X, ... } in one initializer.
    while ($t =~ /\{([^{};]*?"([^"]{3,})"[^{};]*?\bDEVICE_TYPE_([A-Z_]+)[^{};]*)\}/g) { $paired{$2} //= $3; }
    while ($t =~ /\{([^{};]*?\bDEVICE_TYPE_([A-Z_]+)[^{};]*?"([^"]{3,})"[^{};]*)\}/g) { $paired{$3} //= $2; }
    while ($t =~ /\bREGISTER_\w*DETECTOR\w*\s*\(\s*"([^"]+)"/g) { push @rows, [$1, $dir]; }
}}, "$root/Controllers");

my @kw = (
  [qr/Bungee|Mouse Dock|Charging Dock/i, 'ACCESSORY'],
  [qr/Mouse ?(mat|pad)|\bMat\b|\bPad\b(?!.*(Key|Game))|QCK|Goliathus|Firefly|Sphex|Strider|Polaris|\bMM\d{3}|Balteus|Scabbard|Sense\b|Desk ?mat/i, 'MOUSEMAT'],
  [qr/Keypad|Tartarus|Orbweaver|Nostromo|Stream ?Deck/i, 'KEYPAD'],
  [qr/Headset Stand|Base Station|Chroma Base|\bST100\b|Headphone Stand|\bStand\b/i, 'HEADSET_STAND'],
  [qr/Keyboard|Huntsman|BlackWidow|Ornata|Cynosa|DeathStalker|Anansi|Apex|Vulcan|Magma|\bPyro\b|Horde|Isku|Scope|Flare|Falchion|Claymore|Azoth|TUF Gaming K\d|\bK\d{2,3}\b|Alloy|Strafe|\bG(213|413|512|513|610|810|815|910|915|PRO)\b(?!.*Mouse)|TKL|Keychron|Ducky|Wooting|Corsair K|Mechanical/i, 'KEYBOARD'],
  [qr/Mouse|DeathAdder|Basilisk|Viper|Naga|Mamba|Lancehead|Orochi|Abyssus|Atheris|Cobra|Gladius|Spatha|Chakram|Keris|Harpe|Pugio|Strix Impact|Strix Evolve|Rival|Sensei|Aerox|Prime|Kone|Kain|Burst|Nyth|Kova|Model [ODI]|M65|Harpoon|Glaive|Ironclaw|Dark Core|Nightsword|Sabre|Scimitar|Katar|Pulsefire|Superlight|\bG\d0\d\b|\bG[3-9]0\d\b/i, 'MOUSE'],
  [qr/Headset|Kraken (7\.1|V\d|Ultimate|Tournament|Kitty|BT)|Arctis|Barracuda|Nari|Man O.War|Tiamat|Electra|Thresher|Cloud|\bVoid\b|Virtuoso|\bHS\d{2}|Delta|Earphones|Headphones/i, 'HEADSET'],
  [qr/\bBlade\b|Razer Book|Laptop|Notebook|Zephyrus|Strix SCAR|Strix G\d|TUF Gaming [AF]\d|Legion|Omen|Predator|Aorus \d+[A-Z]? |ROG Flow/i, 'LAPTOP'],
  [qr/Gamepad|Wolverine|Raiju|Kishi|DualSense|DualShock|\bAlly\b|Gaming Controller/i, 'GAMEPAD'],
  [qr/\bMic\b|Microphone|Seiren|Quadcast|\bWave\b/i, 'MICROPHONE'],
  [qr/Speaker|Nommo|Leviathan|Soundbar|amBX/i, 'SPEAKER'],
  [qr/GeForce|Radeon|\bRTX\b|\bGTX\b|\bRX \d|\bArc A\d|\bGPU\b|Graphics/i, 'GPU'],
  [qr/DRAM|DDR\d|\bRAM\b|Trident|Vengeance|Dominator|Fury|Ballistix|T-Force|Spectrix|Memory/i, 'DRAM'],
  [qr/Motherboard|Mainboard|\b[ABHXZ]\d{3}[A-Z]?\b|Crosshair|Maximus|Aorus (Master|Elite|Pro|Ultra|Xtreme)|MAG |MPG |MEG |Polychrome|Mystic Light|Aura (Motherboard|Addressable)|Fusion/i, 'MOTHERBOARD'],
  [qr/Cooler|\bAIO\b|\bFan|Pump|Kraken [XZ]|Ryujin|Ryuo|Capellix|Wraith|Hydro|Liquid|Galahad|\bLCD\b|Elite (LCD|V\d)/i, 'COOLER'],
  [qr/Monitor|\bPG\d|\bXG\d|Display/i, 'MONITOR'],
  [qr/\bCase\b|Chassis|Tower/i, 'CASE'],
  [qr/SSD|NVMe|Storage|\bDrive\b/i, 'STORAGE'],
  [qr/Strip|\bLED|Hub\b|ARGB|Lighting Node|Commander|Ambi|Lightbar|Controller|Node|Smart Device|Prism|Govee|Nanoleaf|Hue|WLED|Yeelight|Wiz\b/i, 'LEDSTRIP'],
  [qr/Lamp|Bulb|\bLight/i, 'LIGHT'],
);
my %cat = (
  KEYBOARD => 'Keyboards', MOUSE => 'Mice', MOUSEMAT => 'Mousemats', HEADSET => 'Headsets',
  HEADSET_STAND => 'Accessories', KEYPAD => 'Keypads', LAPTOP => 'Laptops', GAMEPAD => 'Gamepads',
  MICROPHONE => 'Speakers & mics', SPEAKER => 'Speakers & mics', ACCESSORY => 'Accessories',
  MOTHERBOARD => 'Motherboards', DRAM => 'RAM', GPU => 'Graphics cards', COOLER => 'Coolers & fans',
  CASE => 'Cases & storage', STORAGE => 'Cases & storage', LEDSTRIP => 'LED strips & ambilight',
  LIGHT => 'Lights', MONITOR => 'Monitors', VIRTUAL => 'Accessories',
);
# Names the tables and keywords above get wrong or miss.
my @fix = (
  [qr/Aura Core|Lenovo 5|Ideapad|Legion/i, "LAPTOP"],
  [qr/Cerberus|Sagaris|Everest/i, "KEYBOARD"],
  [qr/Strix Claw|Bloody W[0-9]|TUF Gaming M[0-9]|Revenger|Genesis (Thor|Xenon)|Corsair M[0-9][0-9]|Diamondback|Hanbo/i, "MOUSE"],
  [qr/Bloody MP/i, "MOUSEMAT"],
  [qr/Throne|ST100|Mug Holder/i, "HEADSET_STAND"],
  [qr/Cooler Master [CM]K\d/i, "KEYBOARD"],
  [qr/GeForce|Radeon|Intel Arc/i, "GPU"],
  [qr/Strix LC|Trinity|Universal Screen|THICC|Kraken 20\d\d/i, "COOLER"],
  [qr/Arion/i, "STORAGE"],
  [qr/O11 Dynamic/i, "CASE"],
  [qr/AURA Terminal|Strimer|Chroma HDK/i, "LEDSTRIP"],
  [qr/Receiver|Dock|Razer Core|Webmail|HID++/i, "ACCESSORY"],
  [qr/SoundBlaster/i, "SPEAKER"],
  [qr/GaiZhongGai|Stream Deck/i, "KEYPAD"],
  [qr/Kasa/i, "LIGHT"],
  [qr/Hotas/i, "GAMEPAD"],
  [qr/Elo 7.1|Siberia/i, "HEADSET"],
);
my (%seen, $guessed);
for my $r (sort { lc $a->[0] cmp lc $b->[0] } @rows) {
    my ($n, $d) = @$r;
    next if $seen{lc $n}++;
    my @dt = grep { $_ ne 'DEVICE_TYPE_UNKNOWN' } keys %{ $dirtypes{$d} || {} };
    s/DEVICE_TYPE_// for @dt;
    my %ok = map { $_ => 1 } @dt;
    my $t;
    for my $k (@fix) { if ($n =~ $k->[0]) { $t = $k->[1]; last } }
    $t //= $paired{$n};
    $t = undef if $t && !$cat{$t};
    $t //= $dt[0] if @dt == 1;
    unless ($t) {
        for my $k (@kw) { if ($n =~ $k->[0] && (!%ok || $ok{$k->[1]})) { $t = $k->[1]; last } }
    }
    unless ($t) {
        for my $k (@kw) { if ($n =~ $k->[0]) { $t = $k->[1]; last } }
    }
    unless ($t) { $t = 'ACCESSORY'; $guessed++; print STDERR "guess\t$n\t$d\t@dt\n"; }
    print "$n\t$cat{$t}\n";
}
print STDERR "fallbacks: ", ($guessed // 0), "\n";
