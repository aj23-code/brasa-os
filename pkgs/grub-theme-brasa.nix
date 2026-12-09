# Brasa theme for the installer ISO's GRUB boot menu (assets/grub/).
{ stdenvNoCC, librsvg, grub2, inter, makeFontsConf }:
stdenvNoCC.mkDerivation {
  pname = "grub-theme-brasa";
  version = "0.1";
  src = ../assets/grub;

  nativeBuildInputs = [ librsvg grub2 ];
  # The background SVG's wordmark is rasterised at build time and needs the font.
  FONTCONFIG_FILE = makeFontsConf { fontDirectories = [ inter ]; };

  dontBuild = true;
  installPhase = ''
    mkdir -p $out
    rsvg-convert -w 1920 -h 1080 background.svg -o $out/background.png
    grub-mkfont -s 20 -o $out/inter-20.pf2 ${inter}/share/fonts/truetype/InterVariable.ttf
    grub-mkfont -s 22 -o $out/inter-22.pf2 ${inter}/share/fonts/truetype/InterVariable.ttf
    cp theme.txt $out/
  '';
}
