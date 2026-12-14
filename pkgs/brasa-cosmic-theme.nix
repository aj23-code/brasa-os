# brasa-cosmic-theme (ui/cosmic-theme): writes COSMIC's theme, which the COSMIC
# apps (Brasa's core apps) draw in, from the Kindling colours brasa-portal
# passes it, using COSMIC's own theme builder. Built on its own, not with the
# ui/ workspace: COSMIC's libraries come from git with their own copy of iced.
{ lib, rustPlatform }:

rustPlatform.buildRustPackage {
  pname = "brasa-cosmic-theme";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ../ui/cosmic-theme;
    fileset = ../ui/cosmic-theme;
  };
  cargoLock = {
    lockFile = ../ui/cosmic-theme/Cargo.lock;
    # Crates from git: libcosmic (at the commit COSMIC 1.11 is built with) and
    # what its lockfile entries name.
    outputHashes = {
      "atomicwrites-0.4.2" = "sha256-QZSuGPrJXh+svMeFWqAXoqZQxLq/WfIiamqvjJNVhxA=";
      "build_helpers-0.14.0" = "sha256-G90ZcQXnGnDWY39JvJw4lrVa8uFgpLjqFvw/L9JYhi8=";
      "clipboard_macos-0.1.0" = "sha256-WO3JFbE+6ESRAfkxrnEFeZyGuhUHLOKOVHcGQyHwoK0=";
      "smithay-clipboard-0.8.0" = "sha256-GojAFRbhJcP0Rpr+v9WOivgW9x38PZdeBWTbMhkDB3A=";
    };
  };

  meta = {
    description = "Writes COSMIC's theme in Brasa's Kindling colours";
    license = lib.licenses.mit;
    mainProgram = "brasa-cosmic-theme";
  };
}
