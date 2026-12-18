# Other projects' app entries as Brasa shows them: plain names, Brasa's own
# icons (assets/icons/apps, drawn so Settings can recolour them to the
# accent), or hidden from the app menu. Installed with lib.hiPrio so these
# copies win over the originals. Only the [Desktop Entry] group changes:
# translated names are dropped with the name (Brasa is English for now),
# and the apps' own actions (New Window and the like) are kept.
#   entries: [ { src = ".../foo.desktop"; name = "Files"; icon = "brasa-files"; hide = false; } ]
{ lib, runCommand, gawk }:
{ id, entries }:
lib.hiPrio (runCommand "brasa-app-entries-${id}" { nativeBuildInputs = [ gawk ]; } ''
  mkdir -p $out/share/applications
  ${lib.concatMapStrings (e: ''
    awk -v name=${lib.escapeShellArg (e.name or "")} \
        -v icon=${lib.escapeShellArg (e.icon or "")} \
        -v hide=${if e.hide or false then "1" else "0"} '
      /^\[/ { main = ($0 == "[Desktop Entry]"); print; if (main && hide) print "NoDisplay=true"; next }
      main && hide && /^NoDisplay=/ { next }
      main && name != "" && /^Name\[/ { next }
      main && name != "" && /^Name=/ { print "Name=" name; next }
      main && icon != "" && /^Icon=/ { print "Icon=" icon; next }
      { print }
    ' ${e.src} > $out/share/applications/$(basename ${e.src})
  '') entries}
'')
