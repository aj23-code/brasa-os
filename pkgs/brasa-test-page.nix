# Brasa's printer test page (Settings > Printers > Print test page), a PDF
# made from assets/printing/test-page.svg with Inter for its text.
{ runCommand, librsvg, inter, makeFontsConf }:
runCommand "brasa-test-page" {
  nativeBuildInputs = [ librsvg ];
  FONTCONFIG_FILE = makeFontsConf { fontDirectories = [ inter ]; };
} ''
  mkdir -p $out/share/brasa
  rsvg-convert -f pdf -o $out/share/brasa/test-page.pdf ${../assets/printing/test-page.svg}
''
