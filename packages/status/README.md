# status

The home server's status pages: `/` shows the family how requests are going,
`/admin` shows streams, downloads, storage and health to a Jellyfin administrator.
`modules/den/aspects/services/status.nix` runs it.

- `crates/collect` asks the services and works out what to show. It knows
  nothing of the web framework, and has most of the tests.
  Removing things is in two halves: `removal.rs` decides what goes and what
  has to seed first, and `remove.rs` does it.
  When a download isn't imported because the copy that's here is preferred,
  `choose.rs` compares the two (`media.rs` reads the files with mediainfo) and
  goes with either.
- `crates/web` is the pages, on [Topcoat](https://github.com/tokio-rs/topcoat)
  with Tailwind (`styles.css` has the colours).
- `dev/fake.py` fakes every service, with something in every state.

## Working on it

```sh
nix develop .#status    # cargo, topcoat and the Tailwind CLI
dev/run.sh              # http://localhost:4100, rebuilt as files change
cargo test --workspace
```

Log in as `admin`, password `admin`; or as `kid`, password `kid`, who isn't an
administrator. Removing things works too: http://localhost:4200/changes has what
the services were told to change.

## Adding to it

A new area (disks, backups) is: what to ask in `collect/src/poll.rs` or
`system.rs`, kept in `raw.rs`; a module that turns it into what's shown, part
of `Snapshot`; and a page in `web/src/app/admin/`, with a `Section` in
`app.rs` and a tab in `admin.rs`.

## Topcoat's version

Topcoat is experimental, so `Cargo.toml` pins it to the version of nixpkgs'
`topcoat-cli`, and the build stops when they differ. To follow nixpkgs: change
the version, run `cargo update -p topcoat`, read Topcoat's changelog, and look
at every page.
