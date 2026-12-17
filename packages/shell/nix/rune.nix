{ fetchFromGitHub }:

# rune (github.com/anomalyco/rune) at a pinned `dev` revision, for Cargo.toml's path dependency
# through .patched/rune (linked by devenv's enterShell, and by the package's postPatch). To carry
# a fix rune hasn't merged yet, wrap this in applyPatches with the patch under ../patches/.
fetchFromGitHub {
  owner = "anomalyco";
  repo = "rune";
  rev = "041364308d604c930b808da18d56c675ef403038";
  hash = "sha256-PYwf52auZbg4Vi0F/E7iGM/8s1I12UpRPEx90EP3NGg=";
}
