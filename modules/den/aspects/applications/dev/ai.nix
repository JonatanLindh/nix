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

          # Long-running commands go in Rex

          I work in Rex, a terminal multiplexer (the `rex` skill, or
          `rex skill show`; `$REX_BLOCK` is your own terminal). Run anything
          that takes more than about a minute (builds, test suites, servers) in
          a Rex tab, so I can watch it and it survives suspend, Claude's process
          or a tool timeout. Quick commands (grep, `nix eval`, jj,
          `cargo check`) stay in the Bash tool.

          - Locally: a new tab in your own session, without taking focus:
            `rex run --label <job> --focus=false --keep-open --json -- bash -c '<cmd>'`.
            Without `$REX_BLOCK` (you run outside Rex), use a session labeled
            `claude`, as on another machine.
          - On another machine (`rex hosts`, then `rex -S <host> ...`): your own
            session there, labeled `claude`; reuse it if it exists.
          - One tab per independent job; split panes only for things watched
            side by side (a build and `journalctl -f`); another session only for
            a different task or repo.
          - Never split, type into or close my panes, tabs or sessions: only what
            you created.
          - Close your own tabs: a job's in the same command that reads its
            result (`rex wait ...; rex capture ...; rex block close <block> -s
            <session>`), a server's as soon as you've finished testing against
            it. Before your final message, run `rex block list` (with `-s` for
            a session elsewhere) and close every tab you created, unless it
            failed and I should see it, it's still running or waits for my
            password, or I asked for it to stay; then say which one is open
            and why.
          - sudo: say in chat what you'll run as root and why, then run the
            whole root part as one `sudo` command in a new tab (sudo's
            credential cache is per terminal) and notify me which tab waits
            for my password. Never send text or keys to that tab.
          - Get results back with `rex wait <block> -s <session>` in a background
            Bash command (it exits with the command's own status), then
            `rex capture -b <block> -s <session> --trim`. `-b` only finds blocks
            of your own session unless you pass `-s`. If a wait was cut off
            (suspend, lost connection), wait again; `rex block call -b <block>
            -s <session> process` has `last_exit`.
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
