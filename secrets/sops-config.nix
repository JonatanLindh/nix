# Renders .sops.yaml from secrets/recipients.nix (`just sops-config`).
# JSON is valid YAML, so the file is JSON under a comment.
let
  files = import ./recipients.nix;
  escape = builtins.replaceStrings [ "." ] [ "\\." ];
in
''
  # Generated from secrets/recipients.nix by `just sops-config`; do not edit.
  ${builtins.toJSON {
    creation_rules = map (file: {
      path_regex = "^${escape file}$";
      key_groups = [ { age = files.${file}; } ];
    }) (builtins.attrNames files);
  }}
''
