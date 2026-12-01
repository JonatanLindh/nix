# Programming: toolchains, editors, AI tools and containers.
{ __findFile, ... }:
{
  den.aspects.roles.dev = {
    includes = [
      <applications/dev/tools>
      <applications/dev/rust>
      <applications/dev/nix>
      <applications/dev/typst>
      <applications/dev/ai>
      <applications/editors/zed>
      <applications/editors/vscode>
      <virtualization/docker>
    ];
  };
}
