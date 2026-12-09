{ stdenvNoCC, librsvg, makeFontsConf, inter }:
stdenvNoCC.mkDerivation {
  pname = "plymouth-theme-brasa";
  version = "0.1";
  src = ../assets/plymouth;

  nativeBuildInputs = [ librsvg ];
  # The wordmark SVG is rasterised at build time and needs a font.
  FONTCONFIG_FILE = makeFontsConf { fontDirectories = [ inter ]; };

  dontBuild = true;
  installPhase = ''
    dir=$out/share/plymouth/themes/brasa
    mkdir -p $dir
    rsvg-convert -w 192 -h 192 hex.svg -o $dir/hex.png
    rsvg-convert -w 192 -h 192 core.svg -o $dir/core.png
    rsvg-convert -w 300 -h 70 wordmark.svg -o $dir/wordmark.png
    # Passphrase prompt for encrypted disks.
    rsvg-convert -w 360 -h 32 prompt.svg -o $dir/prompt.png
    rsvg-convert -w 320 -h 44 field.svg -o $dir/field.png
    rsvg-convert -w 12 -h 12 bullet.svg -o $dir/bullet.png
    for i in $(seq 0 23); do
      sed "s/@ANGLE@/$((i * 15))/" spinner.svg > spinner-$i.svg
      rsvg-convert -w 64 -h 64 spinner-$i.svg -o $dir/spinner-$i.png
    done
    cp brasa.script $dir/
    substitute brasa.plymouth $dir/brasa.plymouth --subst-var-by out $out
  '';
}
