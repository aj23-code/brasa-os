# Throwaway Kindling test panel (ui/panel-test): a glass status pill and dock as
# layer-shell surfaces, to try iced on Plasma before Brasa's compositor exists.
{
  lib,
  rustPlatform,
  makeWrapper,
  pkg-config,
  wayland,
  libxkbcommon,
  vulkan-loader,
  libGL,
  inter,
  google-fonts,
}:

let
  spaceGrotesk = google-fonts.override { fonts = [ "SpaceGrotesk" ]; };
in

rustPlatform.buildRustPackage {
  pname = "kindling-panel-test";
  version = "0.1.0";

  # Only the UI workspace and the logo it embeds.
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../ui
      ../assets/branding
    ];
  };
  cargoRoot = "ui";
  buildAndTestSubdir = "ui";
  cargoLock.lockFile = ../ui/Cargo.lock;
  cargoBuildFlags = [ "-p" "kindling-panel-test" ];
  # Runs every test: Kindling's contrast, size and motion checks and the panel's
  # hardware detection. A failure fails the build.
  cargoTestFlags = [ "--workspace" ];

  nativeBuildInputs = [ pkg-config makeWrapper ];
  buildInputs = [ wayland libxkbcommon ];

  # wayland, xkbcommon and the GPU libraries are loaded at runtime (dlopen).
  postFixup = ''
    for bin in kindling-panel-test kindling-gallery; do
      wrapProgram $out/bin/$bin \
        --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [ wayland libxkbcommon vulkan-loader libGL ]} \
        --set-default KINDLING_FONT ${inter}/share/fonts/truetype/Inter.ttc \
        --set-default KINDLING_DISPLAY_FONT '${spaceGrotesk}/share/fonts/truetype/SpaceGrotesk[wght].ttf'
    done
  '';

  meta.mainProgram = "kindling-panel-test";
}
