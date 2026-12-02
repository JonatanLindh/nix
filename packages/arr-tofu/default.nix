# OpenTofu with devopsarr's providers for Sonarr, Radarr and Prowlarr, which
# nixpkgs doesn't package: what services/arr applies its wiring with.
{
  lib,
  opentofu,
  terraform-providers,
}:
let
  provider =
    {
      app,
      version,
      hash,
      vendorHash,
    }:
    terraform-providers.mkProvider {
      owner = "devopsarr";
      repo = "terraform-provider-${app}";
      rev = "v${version}";
      inherit hash vendorHash;
      spdx = "MPL-2.0";
      homepage = "https://registry.terraform.io/providers/devopsarr/${app}";
    };
  providers = {
    sonarr = provider {
      app = "sonarr";
      version = "3.6.0";
      hash = "sha256-uIw632qnMAnLZY1vDOIzs9lY5HF5ZSgHUU3PvzsIDcU=";
      vendorHash = "sha256-bBcYcY93NAD33JrvYSGyecYQt9/1qX91bVn6VW+ClXg=";
    };
    radarr = provider {
      app = "radarr";
      version = "2.6.0";
      hash = "sha256-PsoDJg0qh4HCfVUpcXuMrrB5QVW/4j3ccel3StXjC90=";
      vendorHash = "sha256-vJMKCB16eV5lPiny5nWC+oGkqM2EBwR1kDJ4dg9Q0x8=";
    };
    prowlarr = provider {
      app = "prowlarr";
      version = "3.2.2";
      hash = "sha256-mr5L+RPD+YZpYhArUx26qYFHxNjekfHhgHFH1vplnPY=";
      vendorHash = "sha256-d+aqqCFKji44iPhpXPadULzX1fBvDK7BqMUNRkAov9Q=";
    };
  };
in
(opentofu.withPlugins (_: lib.attrValues providers)).overrideAttrs (old: {
  passthru = (old.passthru or { }) // {
    inherit providers;
  };
})
