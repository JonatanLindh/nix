# Public SSH keys of my machines, by host.
#   user: ~/.ssh/id_ed25519.pub. SSH access between hosts (authorized_keys),
#         verifying commit signatures, and editing sops secrets.
#   host: /etc/ssh/ssh_host_ed25519_key.pub. Known host keys, and what sops-nix
#         decrypts the host's secrets with (secrets/recipients.nix).
{
  desktop = {
    user = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGk4THpF1vNxTi0n3U1X1hj4f8HdxtDv8nhQpCbM22Qc";
    host = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIG4BX24Qw4AuEy0ES5pQFNTmovHi29rSpOEt0W75iL4A";
  };
  xps = {
    user = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAYZiCozfeIMXyScCxQY3tnayaBxk51/wsrgGZGPYxZu";
    host = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPBlJX30Dr29k/14BddoWWrpoTBk7MLjrrojR2zGuagD";
  };
}
