# Programming: toolchains, editors and AI tools.
{ __findFile, ... }:
{
  den.aspects.roles.dev = {
    includes = [
      <applications/dev/tools>
      <applications/dev/rust>
      <applications/dev/nix>
      <applications/dev/typst>
      <applications/dev/ai>
      <applications/dev/tangled>
      <applications/editors/zed>
      <applications/editors/vscode>
    ];
  };
}
