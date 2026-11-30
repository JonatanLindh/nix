# Who can decrypt which secrets file. .sops.yaml is generated from this
# (`just sops-config`), and `just check` fails when it is stale or when a
# file is encrypted to other keys than listed here.
#
# Keys are SSH public keys, used as is: sops decrypts with ~/.ssh/id_ed25519
# (asking for its passphrase), sops-nix with the host key (sops.age.sshKeyFile).
# After changing a file's keys: `just sops-config`, then
# `sops updatekeys secrets/<file>.yaml` (needs a key that can already read it).
let
  machines = builtins.attrValues (import ../ssh-keys.nix);
  users = map (keys: keys.user) machines;
  hosts = map (keys: keys.host) machines;
in
{
  # Secrets every host gets
  "secrets/common.yaml" = users ++ hosts;
}
