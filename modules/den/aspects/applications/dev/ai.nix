# AI coding agents.
{
  den.aspects.applications.dev.ai = {
    homeManager = {
      programs.claude-code = {
        enable = true;
        # Merged into ~/.claude/settings.json on activation, which stays
        # writable for what Claude Code saves itself (plugins, permissions)
        mutableSettings = true;
        settings = {
          # No Co-Authored-By trailers or session links in commits and PRs
          attribution = {
            commit = "";
            pr = "";
            sessionUrl = false;
          };
        };
      };
    };
  };
}
