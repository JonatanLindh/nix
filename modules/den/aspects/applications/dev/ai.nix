# AI coding agents.
{
  den.aspects.applications.dev.ai = {
    homeManager = {
      programs.claude-code = {
        enable = true;
        # Merged into ~/.claude/settings.json on activation, which stays
        # writable for what Claude Code saves itself (plugins, permissions)
        mutableSettings = true;
        # ~/.claude/CLAUDE.md, for every project
        context = ''
          # Version control

          I use Jujutsu (`jj`) rather than raw git commands.

          - New projects: initialise and work with `jj` (colocated with git, `jj git init --colocate`).
          - Existing projects with a `.jj` directory: use `jj` commands for all version-control operations (status, diff, log, describe, new, squash, bookmarks, `jj git push`, etc.), not `git`.
          - Existing projects without a `.jj` directory: use git as normal.

          # Long-running commands go in herdr

          Claude Code runs inside herdr (`HERDR_ENV=1`; see `herdr --skill`).
          Run anything that takes more than about a minute (builds, test
          suites, servers) in a herdr pane, so I can watch it and it survives
          suspend, Claude's process or a tool timeout. Quick commands (grep,
          `nix eval`, jj, `cargo check`) stay in the Bash tool.

          - Locally: a new tab in the workspace you run in (`$HERDR_WORKSPACE_ID`).
          - On another machine (`herdr machine list`, then `--machine <label>`):
            your own workspace there, labeled `claude`; reuse it if it exists.
          - One tab per independent job; split panes only for things watched
            side by side (a build and `journalctl -f`); another workspace only
            for a different task or repo.
          - Never split, type into or close my panes, tabs or workspaces: only
            what you created.
          - sudo: say in chat what you'll run as root and why, then run the
            whole root part as one `sudo` command in a new tab (sudo's
            credential cache is per terminal) and notify me which tab waits
            for my password. Never send text or keys to that pane.
          - Get results back by teeing to a log and appending an exit line,
            e.g. `bash -c 'cmd 2>&1 | tee /tmp/x.log; echo EXIT ''${PIPESTATUS[0]} >> /tmp/x.log'`,
            then wait on that line in a background Bash command.
        '';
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
