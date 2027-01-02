# Brasa's binary cache: Brasa's own programs (the shell and compositor,
# patched xwayland-satellite, COSMIC Store) prebuilt by CI
# (.github/workflows/build.yml), so PCs download them instead of compiling
# them on every update. Everything else comes from NixOS's own cache. A
# package the cache doesn't have (a local change, a release older than the
# cache keeps) is still built on the PC, as before.
{ ... }:
{
  nix.settings = {
    extra-substituters = [ "https://brasa-os.cachix.org" ];
    extra-trusted-public-keys = [ "brasa-os.cachix.org-1:SxfTHo4gs9leqKLaVF4vZ72bIo0nmpTsGgFiFhjIJXs=" ];
  };
}
