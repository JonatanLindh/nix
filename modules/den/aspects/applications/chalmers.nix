# Chalmers: Kerberos for kinit/klist, eduVPN, and SSH to its machines with
# GSSAPI.
{
  den.aspects.applications.chalmers = {
    nixos =
      { pkgs, ... }:
      {
        security.krb5 = {
          enable = true;
          settings = {
            libdefaults = {
              default_realm = "CHALMERS.SE";
              default_client_realm = "CHALMERS.SE";
              default_principal = "lindhjon@CHALMERS.SE";
              dns_lookup_realm = false;
              dns_lookup_kdc = true;
              forwardable = true;
            };
            domain_realm = {
              ".chalmers.se" = "CHALMERS.SE";
              "chalmers.se" = "CHALMERS.SE";
            };
          };
        };

        # Only want kinit/klist, not Kerberos logins
        security.pam.krb5.enable = false;

        environment.systemPackages = [
          pkgs.krb5
          pkgs.eduvpn-client
        ];
      };

    homeManager =
      { pkgs, ... }:
      {
        programs.ssh = {
          package = pkgs.openssh_gssapi;
          settings = {
            "vera" = {
              Hostname = "vera2.c3se.chalmers.se";
              User = "lindhjon";
              IdentityFile = "~/.ssh/id_ed25519";
              ForwardAgent = "yes";
            };
            "chalmers" = {
              Hostname = "remote12.chalmers.se";
              User = "lindhjon";
              ForwardAgent = "yes";
              GSSAPIAuthentication = "yes";
              GSSAPIDelegateCredentials = "yes";
            };
          };
        };
      };
  };
}
